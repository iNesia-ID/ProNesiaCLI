# Autostart.ps1
# Dipakai installer, Start-Bridge dan uninstaller: cara Windows menyalakan bridge saat login.
# Autostart memakai nilai HKCU Run yang memanggil wscript.exe langsung (tidak bergantung asosiasi file .vbs),
# dan launcher mencari Node.js setiap kali jalan, jadi path Node yang berubah tidak mematikan autostart.

# Shared by install, start and uninstall: how Windows starts the bridge at login.
$script:ProNesiaRunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$script:ProNesiaApprovedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$script:ProNesiaRunName = 'ProNesiaCLI'

function Get-ProNesiaLauncher([string]$InstallRoot) { return (Join-Path $InstallRoot 'scripts\Start-Hidden.vbs') }

function Get-ProNesiaWscript { return (Join-Path $env:SystemRoot 'System32\wscript.exe') }

function Get-ProNesiaAutostartCommand([string]$InstallRoot) {
    return ('"' + (Get-ProNesiaWscript) + '" //Nologo "' + (Get-ProNesiaLauncher $InstallRoot) + '"')
}

# Starts the bridge now through the same launcher Windows uses at login.
function Start-ProNesiaLauncher([string]$InstallRoot) {
    Start-Process -FilePath (Get-ProNesiaWscript) -ArgumentList @('//Nologo', ('"' + (Get-ProNesiaLauncher $InstallRoot) + '"'))
}

# The launcher tries this Node.js first, then PATH and the usual install folders.
function Save-ProNesiaNodePath([string]$DataPath, [string]$NodePath) {
    if (-not $NodePath -or -not (Test-Path -LiteralPath $NodePath -PathType Leaf)) { return }
    New-Item -ItemType Directory -Path $DataPath -Force | Out-Null
    [IO.File]::WriteAllText((Join-Path $DataPath 'node-path.txt'), $NodePath, [Text.Encoding]::Unicode)
}

# Versions up to 0.5.12 put ProNesiaCLI.vbs (older: ProNesiaCLI.lnk) in the Startup folder.
function Get-ProNesiaLegacyAutostart {
    $startup = [Environment]::GetFolderPath('Startup')
    return @(@('ProNesiaCLI.vbs', 'ProNesiaCLI.lnk') | ForEach-Object { Join-Path $startup $_ } | Where-Object { Test-Path -LiteralPath $_ })
}

function Test-ProNesiaAutostartTarget([string]$Content, [string]$InstallRoot) {
    $targets = @((Get-ProNesiaLauncher $InstallRoot), (Join-Path $InstallRoot 'bridge\supervisor.mjs'),
        (Join-Path $InstallRoot '.pronesia\start-hidden.vbs'))
    foreach ($target in $targets) {
        if ($Content.IndexOf($target, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
    }
    return $false
}

function Test-ProNesiaLegacyAutostart([string]$Path, [string]$InstallRoot) {
    if ($Path -like '*.lnk') {
        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($Path)
        $content = $shortcut.TargetPath + ' ' + $shortcut.Arguments
    } else {
        $content = [string](Get-Content -LiteralPath $Path -Raw)
    }
    return (Test-ProNesiaAutostartTarget $content $InstallRoot)
}

# True when login autostart (current or pre-0.5.13 Startup-folder kind) starts the bridge in this install folder.
# Another install folder has its own token, so autostart is never moved over to it from here.
function Test-ProNesiaAutostart([string]$InstallRoot) {
    $name = $script:ProNesiaRunName
    $value = [string](Get-ItemProperty -LiteralPath $script:ProNesiaRunKey -Name $name -ErrorAction SilentlyContinue).$name
    if (Test-ProNesiaAutostartTarget $value $InstallRoot) { return $true }
    foreach ($path in (Get-ProNesiaLegacyAutostart)) {
        if (Test-ProNesiaLegacyAutostart $path $InstallRoot) { return $true }
    }
    return $false
}

# True when the user switched ProNesiaCLI off in Task Manager > Startup apps (Windows keeps that choice here).
function Test-ProNesiaAutostartDisabled {
    $name = $script:ProNesiaRunName
    $bytes = (Get-ItemProperty -LiteralPath $script:ProNesiaApprovedKey -Name $name -ErrorAction SilentlyContinue).$name
    return ($bytes -is [byte[]] -and $bytes.Length -gt 0 -and ($bytes[0] -band 1) -eq 1)
}

function Enable-ProNesiaAutostart([string]$InstallRoot) {
    if (-not (Test-Path -LiteralPath $script:ProNesiaRunKey)) { New-Item -Path $script:ProNesiaRunKey -Force | Out-Null }
    Set-ItemProperty -LiteralPath $script:ProNesiaRunKey -Name $script:ProNesiaRunName -Value (Get-ProNesiaAutostartCommand $InstallRoot)
    foreach ($path in (Get-ProNesiaLegacyAutostart)) { Remove-Item -LiteralPath $path -Force }
}

function Disable-ProNesiaAutostart([string]$InstallRoot) {
    $name = $script:ProNesiaRunName
    $entry = Get-ItemProperty -LiteralPath $script:ProNesiaRunKey -Name $name -ErrorAction SilentlyContinue
    $value = [string]$entry.$name
    if (-not $InstallRoot -or -not $value -or (Test-ProNesiaAutostartTarget $value $InstallRoot)) {
        Remove-ItemProperty -LiteralPath $script:ProNesiaApprovedKey -Name $name -ErrorAction SilentlyContinue
        if ($entry) { Remove-ItemProperty -LiteralPath $script:ProNesiaRunKey -Name $name }
    }
    foreach ($path in (Get-ProNesiaLegacyAutostart)) {
        if (-not $InstallRoot -or (Test-ProNesiaLegacyAutostart $path $InstallRoot)) { Remove-Item -LiteralPath $path -Force }
    }
}

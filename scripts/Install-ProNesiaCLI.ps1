param([switch]$NoAutostart, [switch]$InPlace, [ValidatePattern('^(?:[0-4](?:[,\s]+[0-4])*)?$')][string]$Ai = '')
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$isPackage = Test-Path -LiteralPath (Join-Path $source 'PACKAGE')
$installRoot = if ($isPackage -and -not $InPlace) { Join-Path $env:LOCALAPPDATA 'ProNesiaCLI' } else { $source }
$version = (Get-Content -LiteralPath (Join-Path $source 'package.json') -Raw | ConvertFrom-Json).version

function Step($number, $text) {
    Write-Progress -Activity 'Memasang ProNesiaCLI' -Status $text -PercentComplete ([int](($number - 1) / 6 * 100))
    Write-Host ''
    Write-Host ("  [{0:00}/06] {1}" -f $number, $text) -ForegroundColor Cyan
}
function Ok($text) { Write-Host ('      OK  ' + $text) -ForegroundColor Green }
function Info($text) { Write-Host ('      ' + $text) -ForegroundColor Gray }
function Fail($text) { Write-Progress -Activity 'Memasang ProNesiaCLI' -Completed; Write-Host ''; Write-Host ('  GAGAL  ' + $text) -ForegroundColor Red; exit 1 }

Write-Host ''
Write-Host '  PRONESIA CLI' -ForegroundColor Cyan
Write-Host ("  v$version  |  Roblox Studio Development Kit") -ForegroundColor White
Write-Host '  Animasi, terminal AI, dan alat proyek dalam satu workspace.' -ForegroundColor Gray
Write-Host ''
Info ("Lokasi program: $installRoot")
Info $(if ($NoAutostart) { 'Autostart: nonaktif' } else { 'Autostart: aktif setelah login Windows' })

# 1. Requirements
Step 1 'Memeriksa Windows dan Node.js'
$build = [Environment]::OSVersion.Version.Build
if ($build -lt 17763) { Fail 'Butuh Windows 10 versi 1809 atau lebih baru (atau Windows 11).' }
Ok ("Windows build $build")
# Validasi paket sebelum mengunduh atau menghentikan bridge yang sedang dipakai.
foreach ($required in @('bridge\server.mjs', 'bridge\supervisor.mjs', 'scripts\Plugin-Xml.ps1', 'scripts\Autostart.ps1', 'scripts\Start-Hidden.vbs', 'skills')) {
    if (-not (Test-Path -LiteralPath (Join-Path $source $required))) { Fail ("Paket tidak lengkap: $required") }
}
$modelPath = Join-Path $source 'dist\ProNesiaCLI.rbxmx'
if (-not (Test-Path -LiteralPath $modelPath)) {
    if ($isPackage) { Fail 'Plugin dist tidak ditemukan. Ekstrak ulang paket rilis lengkap.' }
    $builder = Join-Path $source 'scripts\build_plugin.py'
    if (-not (Test-Path -LiteralPath $builder)) { Fail 'Script build tidak ditemukan. Gunakan checkout atau paket rilis lengkap.' }
    $pythonLauncher = Get-Command py.exe -ErrorAction SilentlyContinue
    $pythonCommand = Get-Command python.exe -ErrorAction SilentlyContinue
    Info 'Checkout source terdeteksi. Membangun plugin lokal (memerlukan Python 3.10+)...'
    if ($pythonLauncher) { & $pythonLauncher.Source -3 $builder }
    elseif ($pythonCommand) { & $pythonCommand.Source $builder }
    else { Fail 'Python 3.10+ diperlukan untuk checkout source. Paket rilis instan tidak memerlukan Python.' }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $modelPath)) { Fail 'Build plugin gagal. Periksa pesan di atas.' }
}

# Finds a usable Node.js (22+): PATH, the usual install folders, or our own portable copy. Installs it when missing:
# winget first, otherwise the official portable build from nodejs.org (no admin rights needed).
function Get-NodeMajor($exe) { try { return [int]((& $exe --version).TrimStart('v').Split('.')[0]) } catch { return 0 } }
function Find-Node {
    $candidates = @()
    $cmd = Get-Command node.exe -ErrorAction SilentlyContinue
    if ($cmd) { $candidates += $cmd.Source }
    $candidates += @((Join-Path $env:ProgramFiles 'nodejs\node.exe'), (Join-Path $env:LOCALAPPDATA 'Programs\nodejs\node.exe'),
        (Join-Path $env:LOCALAPPDATA 'ProNesiaCLI\node\node.exe'))
    foreach ($exe in $candidates) { if ($exe -and (Test-Path -LiteralPath $exe) -and (Get-NodeMajor $exe) -ge 22) { return $exe } }
    return $null
}
function Install-PortableNode {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
    Info 'Mengambil versi Node.js LTS dari nodejs.org...'
    $index = Invoke-RestMethod -Uri 'https://nodejs.org/dist/index.json' -TimeoutSec 30
    $release = $index | Where-Object { $_.lts -and [int]($_.version.TrimStart('v').Split('.')[0]) -ge 22 -and ($_.files -contains "win-$arch-zip") } | Select-Object -First 1
    if (-not $release) { throw 'Versi Node.js LTS tidak ditemukan.' }
    $name = "node-$($release.version)-win-$arch"
    $temporary = Join-Path $env:TEMP ('ProNesiaCLI-node-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temporary -Force | Out-Null
    $zip = Join-Path $temporary "$name.zip"
    $oldProgress = $ProgressPreference
    try {
        $ProgressPreference = 'SilentlyContinue'
        Info ("Mengunduh Node.js $($release.version) ($arch)...")
        Invoke-WebRequest -Uri "https://nodejs.org/dist/$($release.version)/$name.zip" -OutFile $zip -UseBasicParsing -TimeoutSec 600
        # Cocokkan hash sebelum mengekstrak executable yang akan dijalankan.
        $manifest = (Invoke-WebRequest -Uri "https://nodejs.org/dist/$($release.version)/SHASUMS256.txt" -UseBasicParsing -TimeoutSec 30).Content
        $pattern = '^([a-fA-F0-9]{64})\s+' + [regex]::Escape("$name.zip") + '\s*$'
        $expected = @($manifest -split "`n" | Where-Object { $_ -match $pattern })
        if ($expected.Count -ne 1) { throw 'Checksum Node.js tidak ditemukan atau ambigu.' }
        $expectedHash = ($expected[0] -split '\s+')[0]
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expectedHash) { throw 'Checksum Node.js tidak cocok. Instalasi dibatalkan.' }
        Expand-Archive -LiteralPath $zip -DestinationPath $temporary -Force
        $target = Join-Path $env:LOCALAPPDATA 'ProNesiaCLI\node'
        if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }
        New-Item -ItemType Directory -Path (Split-Path $target) -Force | Out-Null
        Move-Item -LiteralPath (Join-Path $temporary $name) -Destination $target
    } finally {
        $ProgressPreference = $oldProgress
        Remove-Item -LiteralPath $temporary -Recurse -Force -ErrorAction SilentlyContinue
    }
    # PATH pengguna membuat Node dan CLI tersedia pada terminal berikutnya.
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (($userPath -split ';') -contains $target)) { [Environment]::SetEnvironmentVariable('Path', ($(if ($userPath) { "$userPath;" } else { '' }) + $target), 'User') }
    $env:Path = "$target;$env:Path"
    return (Join-Path $target 'node.exe')
}

$nodeExe = Find-Node
if (-not $nodeExe) {
    Info 'Node.js 22+ belum ada. Memasang otomatis (sekali saja)...'
    if (Get-Command winget.exe -ErrorAction SilentlyContinue) {
        try {
            winget.exe install -e --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements --silent | Out-Host
            $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
        } catch { Info ('winget gagal: ' + $_.Exception.Message) }
        $nodeExe = Find-Node
    }
    if (-not $nodeExe) {
        try { $nodeExe = Install-PortableNode } catch { Info ('Unduhan gagal: ' + $_.Exception.Message) }
    }
    if (-not $nodeExe) {
        Start-Process 'https://nodejs.org/en/download'
        Fail 'Node.js tidak bisa dipasang otomatis (cek koneksi internet). Halaman unduhan sudah dibuka: pasang versi LTS, lalu jalankan installer ini lagi.'
    }
}
$node = Get-Item -LiteralPath $nodeExe
$nodePath = $node.FullName
Ok ("Node.js " + (& $nodePath --version) + "  ($nodePath)")

# 2. AI command-line tools (optional)
Step 2 'AI CLI untuk tab Terminal (claude / codex / gemini)'
function Refresh-Path {
    $env:Path = ([Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' +
        (Join-Path $env:APPDATA 'npm') + ';' + (Join-Path $env:USERPROFILE '.local\bin') + ';' + (Split-Path $nodePath) + ';' + $env:Path)
}
Refresh-Path
$clis = @(
    @{ Key = '1'; Name = 'Claude Code (Anthropic)'; Command = 'claude'; Package = '@anthropic-ai/claude-code' },
    @{ Key = '2'; Name = 'Codex (OpenAI)'; Command = 'codex'; Package = '@openai/codex' },
    @{ Key = '3'; Name = 'Gemini CLI (Google)'; Command = 'gemini'; Package = '@google/gemini-cli' }
)
# Any version counts as installed.
foreach ($cli in $clis) { $cli.Found = [bool](Get-Command $cli.Command -ErrorAction SilentlyContinue) }
foreach ($cli in $clis) { if ($cli.Found) { Ok ($cli.Name + ' sudah ada') } else { Info ($cli.Name + ': belum ada') } }
$missing = @($clis | Where-Object { -not $_.Found })
if ($missing.Count -gt 0) {
    $answer = $Ai
    if (-not $answer) {
        Write-Host ''
        Write-Host '      Pilih yang mau dipasang (yang sudah ada dilewati):' -ForegroundColor White
        foreach ($cli in $clis) { Write-Host ('        ' + $cli.Key + '. ' + $cli.Name + $(if ($cli.Key -eq '1') { '   (default)' } else { '' }) + $(if ($cli.Found) { '   - sudah ada' } else { '' })) }
        Write-Host '        4. Semua'
        Write-Host '        0. Lewati (bisa dipasang nanti)'
        $answer = Read-Host '      Ketik nomor (boleh beberapa, contoh 1,3). Enter = 1'
        if (-not $answer) { $answer = '1' }
    }
    $keys = @($answer -split '[,\s]+' | Where-Object { $_ })
    if ($keys -contains '4') { $keys = @('1', '2', '3') }
    $npm = Join-Path (Split-Path $nodePath) 'npm.cmd'
    foreach ($cli in $missing) {
        if ($keys -notcontains $cli.Key) { continue }
        Info ('Memasang ' + $cli.Name + '...')
        & cmd.exe /c ('"' + $npm + '" install -g ' + $cli.Package + ' --no-fund --no-audit --loglevel=error') | Out-Host
        Refresh-Path
        if (Get-Command $cli.Command -ErrorAction SilentlyContinue) { Ok ($cli.Name + ' terpasang') }
        else { Info ('Gagal memasang ' + $cli.Name + '. Coba nanti di terminal: npm install -g ' + $cli.Package) }
    }
    # Claude Code on Windows runs its tools through Git Bash.
    if (($keys -contains '1') -and -not (Get-Command git.exe -ErrorAction SilentlyContinue)) {
        if (Get-Command winget.exe -ErrorAction SilentlyContinue) {
            Info 'Claude Code butuh Git for Windows. Memasang lewat winget...'
            try { winget.exe install -e --id Git.Git --accept-source-agreements --accept-package-agreements --silent | Out-Host; Refresh-Path } catch { Info ('winget gagal: ' + $_.Exception.Message) }
        }
        if (Get-Command git.exe -ErrorAction SilentlyContinue) { Ok 'Git for Windows terpasang' }
        else { Info 'Claude Code butuh Git for Windows: pasang dari https://git-scm.com/download/win' }
    }
} else { Ok 'Semua AI CLI sudah ada' }
Info 'Login pertama kali: ketik claude / codex / gemini di tab Terminal, lalu ikuti petunjuk login.'
if (Get-Command devin.exe -ErrorAction SilentlyContinue) { Ok 'Devin CLI sudah ada; ketik devin di tab Terminal.' }
else { Info 'Devin CLI (opsional): gunakan installer Windows resmi di https://docs.devin.ai/cli, lalu buka ulang Studio dan bridge.' }

# 3. Stop an older bridge
Step 3 'Menghentikan bridge lama (kalau ada)'
# First the bridge answering on the port (any install), then every process left from the installed copy: an old
# supervisor or bridge that outlives the shutdown would keep running the old code, or restart it while files are copied.
try {
    & (Join-Path $source 'scripts\Stop-Bridge.ps1') | ForEach-Object { Info $_ }
    if (Test-Path -LiteralPath (Join-Path $installRoot 'bridge')) {
        & (Join-Path $source 'scripts\Stop-Bridge.ps1') -InstallRoot $installRoot -Force | Out-Null
    }
} catch { Fail $_.Exception.Message }

# 4. Copy the program
Step 4 'Memasang program'
if ($installRoot -ne $source) {
    New-Item -ItemType Directory -Path $installRoot -Force | Out-Null
    foreach ($item in @('bridge', 'scripts', 'dist', 'skills')) {
        $target = Join-Path $installRoot $item
        # Windows can hold a folder for a moment after the old bridge exits (antivirus, indexer): retry before giving up,
        # so a half-removed folder never ends up mixed with the new files.
        for ($attempt = 1; Test-Path -LiteralPath $target; $attempt++) {
            try { Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction Stop } catch {
                if ($attempt -ge 8) { Fail ("Folder lama tidak bisa diganti: $target. Tutup Roblox Studio dan terminal yang membuka folder itu, lalu jalankan pronesia install lagi. (" + $_.Exception.Message + ')') }
                Start-Sleep -Milliseconds 500
            }
        }
        Copy-Item -LiteralPath (Join-Path $source $item) -Destination $target -Recurse -Force
    }
    foreach ($file in @('package.json', 'README.md', 'Panduan ProNesiaCLI.html', 'RELEASE-NOTES.md', 'THIRD_PARTY_NOTICES.md')) {
        if (Test-Path -LiteralPath (Join-Path $source $file)) { Copy-Item -LiteralPath (Join-Path $source $file) -Destination $installRoot -Force }
    }
}
$dataPath = Join-Path $installRoot '.pronesia'
New-Item -ItemType Directory -Path $dataPath -Force | Out-Null
Ok ("Program: $installRoot")
# Id of the program files just installed; the bridge reports the id of the files it started from on /health.
$expectedBuild = ([string](& $nodePath (Join-Path $installRoot 'bridge\build.mjs') $installRoot)).Trim()
if ($LASTEXITCODE -ne 0 -or $expectedBuild -notmatch '^[0-9a-f]{12}$') { Fail 'Program yang baru dipasang tidak lengkap. Jalankan pronesia install lagi.' }
Ok ("Data pribadi (token, API key, chat, memori project): $dataPath")

# 5. Studio plugin with this PC's token built in
Step 5 'Memasang plugin Roblox Studio'
$tokenFile = Join-Path $dataPath 'connection-token.txt'
if (-not (Test-Path -LiteralPath $tokenFile)) {
    $bytes = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    [IO.File]::WriteAllText($tokenFile, (-join ($bytes | ForEach-Object { $_.ToString('x2') })))
}
$token = (Get-Content -LiteralPath $tokenFile -Raw).Trim()
if ($token -notmatch '^[0-9a-f]{16,128}$') { Fail 'Format token tidak dikenal di .pronesia\connection-token.txt' }
$model = [IO.File]::ReadAllText((Join-Path $installRoot 'dist\ProNesiaCLI.rbxmx'))
try {
    . (Join-Path $PSScriptRoot 'Plugin-Xml.ps1')
    $configured = New-ProNesiaPluginXml -Model $model -Token $token
    $pluginsPath = Join-Path $env:LOCALAPPDATA 'Roblox\Plugins'
    New-Item -ItemType Directory -Path $pluginsPath -Force | Out-Null
    $pluginChanged = [bool](Write-ProNesiaPluginXml -Document $configured -Path (Join-Path $pluginsPath 'ProNesiaCLI.rbxmx'))
} catch { Fail ('Plugin tidak bisa dipasang: ' + $_.Exception.Message) }
Ok ("Plugin: " + (Join-Path $pluginsPath 'ProNesiaCLI.rbxmx') + $(if ($pluginChanged) { '' } else { ' (tidak berubah)' }))

# 6. Background bridge + autostart
Step 6 'Menyalakan bridge di background'
. (Join-Path $PSScriptRoot 'Autostart.ps1')
# Launcher tetap di scripts\ dan mencari Node.js setiap kali jalan; path Node yang dicek installer hanya dicoba pertama.
Save-ProNesiaNodePath $dataPath $nodePath
$oldLauncher = Join-Path $dataPath 'start-hidden.vbs'
if (Test-Path -LiteralPath $oldLauncher) { Remove-Item -LiteralPath $oldLauncher -Force }
if ($NoAutostart) { Disable-ProNesiaAutostart }
else {
    Enable-ProNesiaAutostart $installRoot
    if (Test-ProNesiaAutostartDisabled) { Info 'Catatan: ProNesiaCLI dimatikan di Task Manager > Startup apps. Aktifkan lagi di sana supaya bridge menyala setelah restart.' }
}
# Waits for a bridge on the port; returns its /health answer, or $null when none answers.
function Wait-ProNesiaBridge {
    for ($attempt = 0; $attempt -lt 60; $attempt++) {
        try { $answer = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 1; if ($answer.name -eq 'ProNesiaCLI') { return $answer } } catch { }
        Start-Sleep -Milliseconds 250
    }
    return $null
}
Start-ProNesiaLauncher $installRoot
$health = Wait-ProNesiaBridge
# A bridge that answers with another build is an old one that kept the port (the launcher then does not start a new
# one). Stop it and start the new bridge once more, so the install never reports success on the old code.
if ($health -and $health.build -ne $expectedBuild) {
    Info ('Bridge lama (build ' + $(if ($health.build) { $health.build } else { 'lama' }) + ') masih berjalan. Menghentikannya...')
    try {
        & (Join-Path $installRoot 'scripts\Stop-Bridge.ps1') | Out-Null
        & (Join-Path $installRoot 'scripts\Stop-Bridge.ps1') -InstallRoot $installRoot -Force | Out-Null
    } catch { Info $_.Exception.Message }
    Start-ProNesiaLauncher $installRoot
    $health = Wait-ProNesiaBridge
}
if (-not $health) { Fail ('Bridge tidak mau menyala. Lihat log: ' + (Join-Path $dataPath 'autostart.log') + ' dan ' + (Join-Path $dataPath 'bridge-error.log')) }
if ($health.build -ne $expectedBuild) {
    Fail ('Bridge lama masih berjalan (data: ' + $health.data + '). Restart Windows, lalu jalankan pronesia install lagi.')
}
Ok ("Bridge berjalan di 127.0.0.1:38471 (build $expectedBuild)")
if (-not $NoAutostart) { Ok 'Menyala otomatis setiap login Windows' }

# Start Menu shortcuts and an entry in Settings > Apps (so it can be uninstalled like any app)
if ($installRoot -ne $source -or $isPackage) {
    try {
        $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'ProNesiaCLI'
        New-Item -ItemType Directory -Path $menu -Force | Out-Null
        $shell = New-Object -ComObject WScript.Shell
        $guideLink = $shell.CreateShortcut((Join-Path $menu 'Panduan ProNesiaCLI.lnk'))
        $guideLink.TargetPath = Join-Path $installRoot 'Panduan ProNesiaCLI.html'; $guideLink.Save()
        $startLink = $shell.CreateShortcut((Join-Path $menu 'Start ProNesiaCLI.lnk'))
        $startLink.TargetPath = Get-ProNesiaWscript; $startLink.Arguments = ('//Nologo "' + (Get-ProNesiaLauncher $installRoot) + '"')
        $startLink.WorkingDirectory = $installRoot; $startLink.Save()
        $uninstallLink = $shell.CreateShortcut((Join-Path $menu 'Uninstall ProNesiaCLI.lnk'))
        $uninstallArgs = '-NoLogo -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $installRoot 'scripts\Uninstall-ProNesiaCLI.ps1') + '"'
        $powershellPath = Join-Path $PSHOME 'powershell.exe'
        $uninstallLink.TargetPath = $powershellPath; $uninstallLink.Arguments = $uninstallArgs; $uninstallLink.WorkingDirectory = $installRoot; $uninstallLink.Save()
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProNesiaCLI'
        New-Item -Path $key -Force | Out-Null
        $values = @{ DisplayName = 'ProNesiaCLI'; DisplayVersion = $version; Publisher = 'ProNesia'; InstallLocation = $installRoot;
            UninstallString = ('"' + $powershellPath + '" ' + $uninstallArgs); DisplayIcon = $powershellPath }
        foreach ($name in $values.Keys) { Set-ItemProperty -Path $key -Name $name -Value $values[$name] }
        Set-ItemProperty -Path $key -Name 'NoModify' -Value 1 -Type DWord; Set-ItemProperty -Path $key -Name 'NoRepair' -Value 1 -Type DWord
        Ok 'Shortcut di Start Menu dan entri di Settings > Apps'
    } catch { Info ('Shortcut/Apps entry dilewati: ' + $_.Exception.Message) }
}

# Done
Write-Progress -Activity 'Memasang ProNesiaCLI' -Completed
$studioMcp = Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA 'Roblox\mcp.bat')
$studioRunning = @(Get-Process -Name 'RobloxStudioBeta' -ErrorAction SilentlyContinue).Count -gt 0
# Studio's own setting "Reload plugin on file changes" reloads a local plugin when its file changes. Only read here, never changed.
$studioReloads = $false
try {
    $globalSettings = Get-ChildItem -LiteralPath (Join-Path $env:LOCALAPPDATA 'Roblox') -Filter 'GlobalSettings_*.xml' -ErrorAction Stop | Select-Object -First 1
    if ($globalSettings) { $studioReloads = (Get-Content -LiteralPath $globalSettings.FullName -Raw) -match 'name="ReloadLocalPluginsOnChange">true<' }
} catch { $studioReloads = $false }
Write-Host ''
Write-Host '  SELESAI! Langkah berikutnya:' -ForegroundColor Green
$n = 1
if ($studioRunning -and -not $pluginChanged) {
    # Bridge-only update: the running plugin reconnects to the new bridge by itself.
    Write-Host ("   $n. Studio tidak perlu dibuka ulang: plugin tidak berubah dan tersambung lagi sendiri ke bridge baru.") -ForegroundColor White; $n++
}
elseif ($studioRunning -and $studioReloads) {
    Write-Host ("   $n. Studio memuat ulang plugin baru sendiri (setelan 'Reload plugin on file changes' aktif). Tidak perlu tutup Studio.") -ForegroundColor White; $n++
}
elseif ($studioRunning) {
    Write-Host ("   $n. Plugin berubah. Tutup lalu buka lagi Roblox Studio sekali supaya plugin baru termuat.") -ForegroundColor White; $n++
    Write-Host ("      Supaya update berikutnya tanpa buka ulang: File > Studio Settings, cari 'reload', nyalakan 'Reload plugin on file changes'.") -ForegroundColor Gray
}
else { Write-Host ("   $n. Buka Roblox Studio dan buka place/map kamu.") -ForegroundColor White; $n++ }
Write-Host ("   $n. Klik tab Plugins > ProNesiaCLI. Kalau Studio minta izin koneksi ke 127.0.0.1, klik Allow.") -ForegroundColor White; $n++
if (-not $studioMcp) {
    Write-Host ("   $n. (Disarankan) Di Studio: Assistant > ... > Manage MCP Servers > aktifkan 'Enable Studio as MCP server'.") -ForegroundColor White; $n++
}
Write-Host ("   $n. Tab Terminal: ketik claude / codex / gemini / devin. Tab AI: isi API key lalu tanya apa saja.") -ForegroundColor White
Write-Host ''
Write-Host ('  Panduan lengkap: ' + (Join-Path $installRoot 'Panduan ProNesiaCLI.html')) -ForegroundColor Gray
Write-Host '  Jangan bagikan folder .pronesia - isinya token dan API key kamu.' -ForegroundColor Yellow
$guide = Join-Path $installRoot 'Panduan ProNesiaCLI.html'
if ((Test-Path -LiteralPath $guide) -and $isPackage) { Start-Process $guide }

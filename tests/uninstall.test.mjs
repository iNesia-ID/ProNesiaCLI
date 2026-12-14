import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';

const read = name => fs.readFileSync(new URL('../scripts/' + name, import.meta.url), 'utf8');
const uninstall = read('Uninstall-ProNesiaCLI.ps1');

test('uninstall is rerunnable and attempts Studio cleanup even when other cleanup fails', () => {
  assert.match(uninstall, /^param\(\[string\]\$InstallRoot\)/);
  assert.match(uninstall, /GetUnresolvedProviderPathFromPSPath\(\$InstallRoot\)/);
  assert.match(uninstall, /try \{ & \$Action \} catch \{[\s\S]+?Write-Warning \$message/);
  assert.match(uninstall, /Invoke-Cleanup 'Bridge'.*'Stop-Bridge\.ps1'\) -InstallRoot \$installRoot -Force/);
  assert.match(uninstall, /Invoke-Cleanup 'Autostart'[\s\S]+?Disable-ProNesiaAutostart \$installRoot/);
  assert.match(uninstall, /'ProNesiaBridgeUpdate' -ErrorAction SilentlyContinue[\s\S]+?Unregister-ScheduledTask -Confirm:\$false/);
  assert.match(uninstall, /Invoke-Cleanup 'Shortcut Start Menu'/);
  assert.match(uninstall, /CurrentVersion\\Uninstall\\ProNesiaCLI/);
  assert.match(uninstall, /\$env:LOCALAPPDATA, \[Environment\]::GetFolderPath\('LocalApplicationData'\)/);
  assert.match(uninstall, /Join-Path \$studioRoot 'Roblox\\Plugins'/);
  assert.match(uninstall, /Join-Path \$plugins 'ProNesiaCLI\.rbxmx'/);
  assert.match(uninstall, /-Filter 'ProNesiaCLI\.rbxmx\.tmp-\*'/);
  assert.match(uninstall, /-lt 5 -and \(Test-Path -LiteralPath \$file\)[\s\S]+?Remove-Item -LiteralPath \$file -Force[\s\S]+?if \(Test-Path -LiteralPath \$file\) \{ throw/);
  assert.match(uninstall, /Get-Process -Name 'RobloxStudioBeta'/);
});

test('uninstall preserves private data unless confirmed and removes the empty standard install', () => {
  assert.match(uninstall, /\(\[string\]\$answer\)\.Trim\(\) -eq 'YA'\) \{\s*Remove-Item -LiteralPath \$data/);
  assert.match(uninstall, /if \(\$installRoot -ieq \$standardRoot\)/);
  assert.match(uninstall, /GetEnvironmentVariable\('Path', 'User'\)[\s\S]+?-ine \$portable[\s\S]+?SetEnvironmentVariable\('Path'/);
  assert.match(uninstall, /Set-Location -LiteralPath \$env:TEMP/);
  assert.match(uninstall, /@\('node', 'bridge', 'scripts', 'dist', 'skills'/);
  assert.match(uninstall, /-and -not \(Test-Path -LiteralPath \$data\)\) \{\s*Remove-Item -LiteralPath \$installRoot -Recurse -Force/);
  assert.match(uninstall, /npm uninstall -g pronesia-cli/);
});

test('bridge stop tries HTTP before falling back to process metadata, not an unverified PID', () => {
  const stop = read('Stop-Bridge.ps1');
  assert.match(stop, /Stop-BridgeGracefully \$health[\s\S]+?'supervisor\.pid', 'bridge\.pid'/);
  assert.match(stop, /Get-CimInstance Win32_Process[\s\S]+?\$ancestors\.ContainsKey\(\[uint32\]\$_\.ProcessId\)/);
  assert.match(stop, /\$command -match \$supervisorPattern -or \$command -match \$serverPattern[\s\S]+?\$_.ExecutablePath\)\.StartsWith\(\$portablePrefix/);
  assert.match(stop, /\$targets = @\(Get-BridgeProcesses[\s\S]+?Stop-Process -Id \$target\.ProcessId -Force/);
});

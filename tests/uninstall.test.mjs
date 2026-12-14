import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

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

test('bridge process discovery can skip CIM or fall back to WMI and Get-Process', () => {
  const stop = read('Stop-Bridge.ps1');
  assert.match(stop, /Get-Process -Name 'node' -ErrorAction SilentlyContinue\)\s+if \(-not \$nodes.Count\) \{ return @\(\) \}/);
  assert.match(stop, /try \{\s+\$processes = @\(Get-CimInstance Win32_Process -ErrorAction Stop\)\s+\} catch \{\s+try \{\s+\$processes = @\(Get-WmiObject Win32_Process -ErrorAction Stop\)\s+\} catch/);
});

const powershell = process.env.PRONESIA_TEST_POWERSHELL || (process.platform === 'win32' ? 'powershell.exe' : '');

test('bridge stop handles unavailable Windows management modules without killing unrelated Node processes',
  { skip: !powershell && 'PowerShell is unavailable' }, t => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-stop-'));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    fs.mkdirSync(path.join(root, '.pronesia'));
    fs.writeFileSync(path.join(root, '.pronesia', 'bridge.pid'), '109003');
    const run = String.raw`
      $ErrorActionPreference = 'Stop'
      $scenario = $env:STOP_TEST_SCENARIO
      $root = $env:STOP_TEST_ROOT
      $portable = (Join-Path $root 'node') + '\node.exe'
      $env:PRONESIA_NODE = $portable
      $owned = if ($scenario -eq 'wmi') { $portable } else { (Join-Path $root 'node') + '\alternate\node.exe' }
      $probe = [pscustomobject]@{ Cim = 0; Wmi = 0; Killed = @() }
      function Invoke-RestMethod { throw 'No bridge health response' }
      function Get-Process($Name, $Id) {
        if ($scenario -eq 'empty' -or $Id) { return }
        [pscustomobject]@{ Id = 109001; Path = $portable }
        if (109002 -notin $probe.Killed) { [pscustomobject]@{ Id = 109002; Path = $owned } }
        [pscustomobject]@{ Id = 109003; Path = (Join-Path $root 'unrelated/node.exe') }
      }
      function Get-CimInstance {
        $probe.Cim++
        throw "The 'Get-CimInstance' command was found in the module 'CimCmdlets', but the module could not be loaded."
      }
      function Get-WmiObject {
        $probe.Wmi++
        if ($scenario -ne 'wmi') { throw 'WMI unavailable too' }
        [pscustomobject]@{ ProcessId = $PID; ParentProcessId = 109001; Name = 'powershell.exe' }
        [pscustomobject]@{ ProcessId = 109001; ParentProcessId = 0; Name = 'node.exe'; ExecutablePath = $portable }
        if (109002 -notin $probe.Killed) {
          [pscustomobject]@{ ProcessId = 109002; ParentProcessId = 0; Name = 'node.exe'; ExecutablePath = $owned }
        }
      }
      function Stop-Process($Id, [switch]$Force) { $probe.Killed += $Id }
      & $env:STOP_TEST_SCRIPT -InstallRoot $root -Force
      if ($scenario -eq 'empty') {
        if ($probe.Cim -or $probe.Wmi -or $probe.Killed.Count) { throw 'Expected no process discovery or termination' }
      } elseif (-not $probe.Cim -or -not $probe.Wmi -or ($probe.Killed -join ',') -ne '109002') {
        throw "Expected to stop only the owned Node process, got: $($probe.Killed -join ',')"
      }
      Write-Output "Verified $scenario"
    `;
    for (const scenario of ['empty', 'wmi', 'get-process']) {
      const result = spawnSync(powershell, ['-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(run, 'utf16le').toString('base64')], {
        encoding: 'utf8',
        env: {
          ...process.env,
          STOP_TEST_ROOT: root,
          STOP_TEST_SCENARIO: scenario,
          STOP_TEST_SCRIPT: fileURLToPath(new URL('../scripts/Stop-Bridge.ps1', import.meta.url)),
        },
      });
      assert.equal(result.status, 0, result.error?.message || result.stderr);
      assert.match(result.stdout, new RegExp('Verified ' + scenario));
    }
  });

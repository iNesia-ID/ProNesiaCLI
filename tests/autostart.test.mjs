import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { listenFailure } from '../bridge/server.mjs';

const read = file => fs.readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf8');

test('login launcher finds Node.js at run time instead of a path frozen at install', () => {
  const vbs = read('scripts/Start-Hidden.vbs');
  // Windows Script Host reads the file in the system code page.
  assert.doesNotMatch(vbs, /[^\x00-\x7f]/);
  assert.match(vbs, /^Option Explicit/m);
  // Install folder comes from the launcher's own location, so nothing install-specific is baked in.
  assert.match(vbs, /GetParentFolderName\(fso\.GetParentFolderName\(WScript\.ScriptFullName\)\)/);
  assert.match(vbs, /bridge\\supervisor\.mjs/);
  assert.match(vbs, /node-path\.txt/);
  assert.match(vbs, /%PATH%/);
  for (const folder of ['%ProgramFiles%\\nodejs\\node.exe', '%LOCALAPPDATA%\\Programs\\nodejs\\node.exe', '%LOCALAPPDATA%\\ProNesiaCLI\\node\\node.exe']) {
    assert.ok(vbs.includes(folder), folder);
  }
  // Every run leaves a line explaining what happened, and a running bridge is not started twice.
  assert.match(vbs, /autostart\.log/);
  assert.match(vbs, /127\.0\.0\.1:38471\/health/);
  assert.match(vbs, /shell\.Run """" & node & """ """ & supervisor & """", 0, False/);
});

test('autostart runs wscript.exe from HKCU Run and replaces the Startup-folder script', () => {
  const autostart = read('scripts/Autostart.ps1');
  assert.match(autostart, /CurrentVersion\\Run'/);
  assert.match(autostart, /System32\\wscript\.exe/);
  assert.match(autostart, /'ProNesiaCLI\.vbs', 'ProNesiaCLI\.lnk'/);
  const install = read('scripts/Install-ProNesiaCLI.ps1');
  assert.match(install, /Enable-ProNesiaAutostart \$installRoot/);
  assert.match(install, /Save-ProNesiaNodePath \$dataPath \$nodePath/);
  assert.doesNotMatch(install, /Copy-Item -LiteralPath \$launcher -Destination \$autostart/);
  assert.match(install, /'scripts\\Autostart\.ps1', 'scripts\\Start-Hidden\.vbs'/);
  // "pronesia start" repairs autostart for its own install folder only (another folder has another token).
  const start = read('scripts/Start-Bridge.ps1');
  assert.match(start, /Test-ProNesiaAutostart \$projectRoot/);
  assert.match(start, /Save-ProNesiaNodePath \$dataPath \$env:PRONESIA_NODE/);
  assert.match(read('scripts/Uninstall-ProNesiaCLI.ps1'), /Disable-ProNesiaAutostart/);
  assert.match(read('bin/pronesia.mjs'), /PRONESIA_NODE: process\.execPath/);
});

test('package ships the launcher with Windows line endings', () => {
  assert.ok(JSON.parse(read('package.json')).files.includes('scripts/*.vbs'));
  assert.match(read('.gitattributes'), /^\*\.vbs text eol=crlf$/m);
});

test('autostart resolves legacy shortcut targets and removes the StartupApproved value', () => {
  const autostart = read('scripts/Autostart.ps1');
  assert.match(autostart, /if \(\$Path -like '\*\.lnk'\)[\s\S]+?\.CreateShortcut\(\$Path\)[\s\S]+?\$shortcut\.TargetPath \+ ' ' \+ \$shortcut\.Arguments/);
  assert.match(autostart, /function Test-ProNesiaAutostart\([\s\S]+?Test-ProNesiaLegacyAutostart \$path \$InstallRoot/);
  const disable = autostart.split('function Disable-ProNesiaAutostart')[1];
  assert.match(disable, /Remove-ItemProperty -LiteralPath \$script:ProNesiaApprovedKey -Name \$name -ErrorAction SilentlyContinue/);
  assert.match(disable, /Test-ProNesiaLegacyAutostart \$path \$InstallRoot\)\) \{ Remove-Item/);
});

test('plugin points to pronesia start instead of reinstalling when the bridge is down', () => {
  const plugin = read('dist/ProNesiaCLI.rbxmx');
  assert.doesNotMatch(plugin, /Run \\"Install ProNesiaCLI\.cmd\\" once/);
  assert.match(plugin, /Bridge is not running\. No reinstall needed: run \\"pronesia start\\"/);
});

test('listen failures are explained in the error log', () => {
  assert.match(listenFailure({ code: 'EACCES' }, 38471), /Port 38471 is blocked by Windows.*excludedportrange/);
  assert.match(listenFailure({ code: 'EADDRINUSE' }, 38471), /used by another program/);
  assert.equal(listenFailure(new Error('boom'), 38471), 'boom');
});

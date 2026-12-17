import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildId, buildFiles } from '../bridge/build.mjs';
import { App } from '../bridge/server.mjs';

const repo = fileURLToPath(new URL('../', import.meta.url));
const read = file => fs.readFileSync(path.join(repo, file), 'utf8');

function fakeInstall(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia build '));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  write('package.json', '{"version":"0.5.12"}');
  write('bridge/server.mjs', 'export const a = 1;\n');
  write('bridge/agents/penjelajah.md', 'name: Penjelajah\n');
  write('scripts/Install-ProNesiaCLI.ps1', 'Write-Host 1\r\n');
  write('scripts/build_plugin.py', 'print(1)\n');
  write('dist/ProNesiaCLI.rbxmx', '<roblox version="4"></roblox>');
  write('.pronesia/connection-token.txt', 'abc');
  write('skills/x/SKILL.md', 'x');
  return { root, write };
}

test('build id: same files give the same id, any program change gives a new id with the same version', t => {
  const { root, write } = fakeInstall(t);
  const first = buildId(root);
  assert.match(first, /^[0-9a-f]{12}$/);
  assert.deepEqual(buildFiles(root), ['bridge/agents/penjelajah.md', 'bridge/server.mjs', 'dist/ProNesiaCLI.rbxmx', 'package.json', 'scripts/Install-ProNesiaCLI.ps1']);
  // A copy of the same files (what the installer puts in %LOCALAPPDATA%) has the same id.
  const copy = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia copy '));
  t.after(() => fs.rmSync(copy, { recursive: true, force: true }));
  fs.cpSync(root, copy, { recursive: true });
  assert.equal(buildId(copy), first);
  // Private data, skills and build tools do not change the id.
  write('.pronesia/chat.json', '{}'); write('skills/x/SKILL.md', 'y'); write('scripts/build_plugin.py', 'print(2)\n');
  assert.equal(buildId(root), first);
  for (const [file, text] of [['bridge/server.mjs', 'export const a = 2;\n'], ['dist/ProNesiaCLI.rbxmx', '<roblox version="4"> </roblox>'],
    ['scripts/Install-ProNesiaCLI.ps1', 'Write-Host 2\r\n'], ['bridge/new.mjs', '']]) {
    const before = buildId(root);
    write(file, text);
    assert.notEqual(buildId(root), before, file);
  }
  assert.throws(() => buildId(path.join(root, 'missing')), /No ProNesiaCLI program files/);
});

test('build id: node bridge/build.mjs prints the id the installer compares with /health', t => {
  const { root } = fakeInstall(t);
  const result = spawnSync(process.execPath, [path.join(repo, 'bridge/build.mjs'), root], { encoding: 'utf8' });
  assert.equal(result.status, 0);
  assert.equal(result.stdout, `${buildId(root)}\n`);
  assert.equal(spawnSync(process.execPath, [path.join(repo, 'bridge/build.mjs')], { encoding: 'utf8' }).stdout.trim(), buildId(repo));
});

test('pronesia --version shows the version and the build id of the package', () => {
  const result = spawnSync(process.execPath, [path.join(repo, 'bin/pronesia.mjs'), '--version'], { encoding: 'utf8' });
  assert.equal(result.status, 0);
  assert.equal(result.stdout, `${JSON.parse(read('package.json')).version} (build ${buildId(repo)})\n`);
});

test('/health reports the build id of the files the bridge started from', async t => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia health '));
  const app = new App(data);
  t.after(async () => { await app.close().catch(() => {}); fs.rmSync(data, { recursive: true, force: true }); });
  await app.listen(0);
  const { port } = app.server.address();
  const health = await (await fetch(`http://127.0.0.1:${port}/health`)).json();
  assert.equal(health.name, 'ProNesiaCLI');
  assert.equal(health.build, buildId(repo));
});

test('installer replaces a bridge that still runs the old code instead of reporting success', () => {
  const install = read('scripts/Install-ProNesiaCLI.ps1');
  // Step 3 stops the bridge on the port, then every leftover process of the installed copy.
  const step3 = install.split("Step 3 '")[1].split("Step 4 '")[0];
  assert.match(step3, /'scripts\\Stop-Bridge\.ps1'\) \| ForEach-Object/);
  assert.match(step3, /'scripts\\Stop-Bridge\.ps1'\) -InstallRoot \$installRoot -Force/);
  // Old folders are removed with retries; a folder that stays is an error, never mixed with new files.
  const step4 = install.split("Step 4 '")[1].split("Step 5 '")[0];
  assert.match(step4, /for \(\$attempt = 1; Test-Path -LiteralPath \$target; \$attempt\+\+\)[\s\S]+?Remove-Item -LiteralPath \$target -Recurse -Force -ErrorAction Stop[\s\S]+?Fail \("Folder lama tidak bisa diganti[\s\S]+?Copy-Item/);
  assert.match(step4, /\$expectedBuild = \(\[string\]\(& \$nodePath \(Join-Path \$installRoot 'bridge\\build\.mjs'\) \$installRoot\)\)\.Trim\(\)/);
  // Step 6 checks the build on /health, stops an old bridge once and starts the new one, and fails rather than lie.
  const step6 = install.split("Step 6 '")[1];
  assert.match(step6, /\$health = Wait-ProNesiaBridge[\s\S]+?if \(\$health -and \$health\.build -ne \$expectedBuild\)[\s\S]+?Stop-Bridge\.ps1'\) -InstallRoot \$installRoot -Force[\s\S]+?Start-ProNesiaLauncher \$installRoot\s+\$health = Wait-ProNesiaBridge/);
  assert.match(step6, /if \(\$health\.build -ne \$expectedBuild\) \{\s+Fail \('Bridge lama masih berjalan/);
  assert.match(step6, /Ok \("Bridge berjalan di 127\.0\.0\.1:38471 \(build \$expectedBuild\)"\)/);
  assert.doesNotMatch(step6, /\.name -eq 'ProNesiaCLI'\) \{ \$ready = \$true/);
  // build.mjs ships in the npm package and is copied with the bridge folder.
  assert.ok(JSON.parse(read('package.json')).files.includes('bridge/'));
});

test('README and the guide give the update without uninstall and how to check the build', () => {
  const readme = read('README.md');
  assert.match(readme, /Tidak perlu uninstall dulu/);
  assert.match(readme, /`pronesia --version` menampilkan versi dan id build/);
  assert.match(read('Panduan ProNesiaCLI.html'), /Tidak perlu uninstall dulu/);
});

test('an update needs no Studio restart unless the plugin itself changed', () => {
  // The writer leaves an identical plugin file alone and tells the installer whether it changed.
  const writer = read('scripts/Plugin-Xml.ps1');
  assert.match(writer, /ToBase64String\(\$old\) -ceq \[Convert\]::ToBase64String\(\$new\)\) \{ return \$false \}/);
  assert.match(writer, /else \{ \[System\.IO\.File\]::Move\(\$temporary, \$fullPath\) \}\s+return \$true/);
  const install = read('scripts/Install-ProNesiaCLI.ps1');
  assert.match(install, /\$pluginChanged = \[bool\]\(Write-ProNesiaPluginXml /);
  // Studio's reload setting is only read, never written.
  assert.match(install, /'name="ReloadLocalPluginsOnChange">true<'/);
  assert.doesNotMatch(install, /Set-Content[^\n]*GlobalSettings|GlobalSettings[^\n]*Set-Content/);
  const done = install.split("Write-Host '  SELESAI!")[1];
  assert.match(done, /if \(\$studioRunning -and -not \$pluginChanged\)[\s\S]+?Studio tidak perlu dibuka ulang/);
  assert.match(done, /elseif \(\$studioRunning -and \$studioReloads\)/);
  assert.match(done, /elseif \(\$studioRunning\) \{[\s\S]+?Reload plugin on file changes/);
  assert.match(read('README.md'), /Studio boleh tetap terbuka/);
});

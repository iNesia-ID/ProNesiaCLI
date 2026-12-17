#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const [command = 'help', ...args] = process.argv.slice(2);
const { version } = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
const help = `ProNesiaCLI ${version}

  pronesia install [--no-autostart] [--ai 0|1|2|3|4|1,3]
  pronesia start          start the bridge now (no reinstall needed; also repairs autostart)
  pronesia stop
  pronesia uninstall
  pronesia ask "<task>" [--place <name>] [--json] [--allow <tool,...>] [--allow-writes]
               [--mode direct|review|plan] [--provider <id>] [--model <name>]
  pronesia places         list the places connected in Roblox Studio
  pronesia telegram [status|token|on|off|pair|unpair]
                          control the AI agent from your phone through your own Telegram bot (off by default)
  pronesia --version     version and build id (the build id changes with every update)

ask uses the built-in AI agent of the AI tab, without the panel. Studio must be open with the place connected.
Tools that change the place are refused unless allowed with --allow run_luau,propose_change or --allow-writes.

Windows 10 (1809+) / Windows 11. Node.js 22+.
AI: 0 skip, 1 Claude, 2 Codex, 3 Gemini, 4 all three npm CLIs.
Devin CLI for the Studio terminal: install separately from https://docs.devin.ai/cli.
`;

function fail(message) { console.error(message); process.exit(1); }
if (['help', '--help', '-h'].includes(command)) {
  console.log(help);
} else if (['--version', '-v'].includes(command)) {
  // The build id changes with every change to the program, also when the version number stays the same.
  const { buildId } = await import('../bridge/build.mjs');
  let build = 'unknown';
  try { build = buildId(root); } catch { /* incomplete package */ }
  console.log(`${version} (build ${build})`);
} else if (command === 'ask' || command === 'places') {
  const { runAsk, runPlaces } = await import('./ask.mjs');
  process.exitCode = await (command === 'ask' ? runAsk(args) : runPlaces(args));
} else if (command === 'telegram') {
  const { runTelegram } = await import('./telegram.mjs');
  process.exitCode = await runTelegram(args);
} else {
  const scripts = { install: 'Install-ProNesiaCLI.ps1', start: 'Start-Bridge.ps1', stop: 'Stop-Bridge.ps1', uninstall: 'Uninstall-ProNesiaCLI.ps1' };
  if (!Object.hasOwn(scripts, command)) fail(`Unknown command: ${command}\n${help}`);
  const options = [];
  for (let i = 0; i < args.length; i++) {
    if (command === 'install' && args[i] === '--no-autostart') options.push('-NoAutostart');
    else if (command === 'install' && args[i] === '--ai' && /^[0-4](,[0-4])*$/.test(args[i + 1] || '')) options.push('-Ai', args[++i]);
    else fail(`Invalid option: ${args[i]}`);
  }
  if (process.platform !== 'win32') fail('ProNesiaCLI requires Windows 10 (1809+) or Windows 11.');
  if (!process.env.LOCALAPPDATA) fail('LOCALAPPDATA is not set.');
  const installed = path.join(process.env.LOCALAPPDATA, 'ProNesiaCLI');
  const packaged = command === 'install' || command === 'uninstall';
  const script = path.join(packaged ? root : installed, 'scripts', scripts[command]);
  if (!fs.existsSync(script)) fail('ProNesiaCLI is not installed. Run: pronesia install');
  if (command === 'uninstall') options.push('-InstallRoot', installed);
  // The scripts remember this Node.js for the login launcher (it still falls back to PATH when it moves).
  const env = { ...process.env, PRONESIA_NODE: process.execPath };
  const result = spawnSync('powershell.exe', ['-NoLogo', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, ...options], { stdio: 'inherit', windowsHide: true, env });
  if (result.error) fail(result.error.message);
  process.exitCode = result.status ?? 1;
}

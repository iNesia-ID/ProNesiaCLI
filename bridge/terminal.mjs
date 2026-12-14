import { STUDIO_API_RULE } from './studio-diagnostics.mjs';
import { PLUGIN_RULE } from './plugins.mjs';
// terminal.mjs
// Pengelola sesi terminal, instruksi CLI, dan sinkronisasi layar incremental.
// Lifecycle child process serta token run harus tetap terikat sesi/proyek yang benar.

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { StringDecoder } from 'node:string_decoder';
import { fileURLToPath } from 'node:url';
import { VTScreen } from './vt-screen.mjs';
import { CLI_LABELS, CLI_IDS, cliCommands, cleanCliCommands, detectCli, pasteSequence, pushHistory } from './cli-commands.mjs';
import { resolveExecutable, CLI_NAMES, writeDevinMcp } from './adapters.mjs';
import { atomic, check, text, id } from './store.mjs';
import { robloxMcpCommand, SCRIPT_READ_RANGE_RULE } from './robloxmcp.mjs';
import { shortDescription } from './skills.mjs';
import { AUTO_TEST, SCREENSHOT_RULE } from './ai.mjs';
import { BUILD_RULES } from './buildkit.mjs';
import { projectMemory } from './memory.mjs';
import { AGENT_WORKFLOW, agentMemory } from './agent-context.mjs';

const helper = fileURLToPath(new URL('../scripts/ConPty.ps1', import.meta.url));
const mcpScript = fileURLToPath(new URL('./mcp.mjs', import.meta.url));
const studioMcpScript = fileURLToPath(new URL('./robloxmcp-stdio.mjs', import.meta.url));
const psQuote = value => `'${String(value).replaceAll("'", "''")}'`;
const batchQuote = value => `"${String(value).replaceAll('%', '%%').replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/, '$1$1')}"`;
function tomlLiteral(value) {
  if (Array.isArray(value)) return `[${value.map(tomlLiteral).join(',')}]`;
  if (typeof value !== 'string') return String(value);
  check(!value.includes("'''"), 'CLI paths cannot contain three consecutive apostrophes');
  return value.includes("'") ? `'''${value}'''` : `'${value}'`;
}
// Instructions every CLI reads at start (AGENTS.md / CLAUDE.md / GEMINI.md).
export function contextText(studioMcp, studioId, skills = [], autoTest = false, memory = {}) {
  const lines = [
    '# Roblox Studio session (ProNesiaCLI)',
    "You are working inside the user's open Roblox Studio place.",
    '',
    '## Project workflow',
    `- ${AGENT_WORKFLOW}`,
    '- For each new project task in this terminal, refresh session memory with the pronesia tool get_context (section: "work"); do not rely on the startup copy below.',
    '',
    '## How to work',
    PLUGIN_RULE,
    STUDIO_API_RULE,
    '- Complete offline plugins: use manage_hosted_plugin with nesia-plugin-v1 packages. Read custom_plugin_reference first; use ctx for panels, settings and lifecycle. Legacy custom command tools are separate and do not appear in the offline library.',
    '- Enabled Connectors MCP tools are exposed through pronesia with mcp_ names. Use REA tools when the connected server provides them and artifact analysis is needed.',
    '- Pick sensible defaults (size, materials, colors, position near the spawn/origin) and mention them afterwards in one line.',
    '- Ask a question only when the request is impossible to do without it.',
    '- Studio Undo (Ctrl+Z) reverts changes. The ProNesiaCLI folder (ReplicatedStorage or ServerStorage) holds this plugin\'s docs/flow data: not game code, never edit it.',
    '- Reply style (default): work silently, then report only the result in 1-3 short lines — what was made or changed and where (e.g. "Done: Model \'Jembatan\' in Workspace, 40 studs, wood planks."). No greeting, no restating the request, no plan, no step-by-step narration, no explanation of how it works, no code listing, no tips or follow-up offers. If something failed, say what failed and the one next step. Explain, teach or show code only when the user asks (e.g. "jelaskan", "kenapa", "bagaimana", "tunjukkan kodenya") or when the question itself is asking for an explanation.',
  ];
  if (studioMcp) {
    lines.push(
      '- GUI (ScreenGui, HUD, shop, menu…): read_skill("roblox-ui-studio"), write the screen as an rbxui document, pronesia ui_check then ui_install (ui_pull to edit an existing GUI, ui_examples for templates), screenshot and fix (2-4 rounds).\n' +
      '- Reference images: when the user gives an image (or its path) for a build, analyse it first (parts, proportions measured from the picture, counts, colours, materials), make a task list, build it part by part as a faithful replica, then screenshot from the same angle, compare with the image and fix the differences (up to 3 rounds).\n' +
      '- Building models: pronesia run_luau (it preloads the Build kit and returns a quality report; Roblox_Studio execute_luau does not have the kit); big builds in stages, structure first and then details, each checked with the report and a screenshot. ' + BUILD_RULES('pronesia run_luau'),
      '- generate_procedural_model / generate_mesh are slow AI generators: use them only when the user asks for a generated/realistic mesh. insert_asset only for marketplace items.',
      `- Editing scripts: script_read or script_grep the target, then multi_edit. ${SCRIPT_READ_RANGE_RULE}`,
      '- ' + SCREENSHOT_RULE(autoTest).replaceAll('roblox_screen_capture', 'Roblox_Studio screen_capture'),
      ...(autoTest ? ['- ' + AUTO_TEST.replaceAll('roblox_start_stop_play', 'Roblox_Studio start_stop_play').replaceAll('roblox_get_console_output', 'Roblox_Studio get_console_output')] : []),
      studioId ? `- studio_id for this place: "${studioId}" — pass it directly; do not call list_roblox_studios.` : '- Call list_roblox_studios once for the studio_id and reuse it.',
    );
  } else {
    lines.push(
      '- Building models and changing the place: pronesia run_luau; big builds in stages (structure, then details). ' + BUILD_RULES('pronesia run_luau'),
      '- Editing scripts: read_script, then propose_change (applied after the user approves it in the Changes tab).',
      '- Tip for the user: enabling Roblox Studio as MCP server (Assistant > ... > Manage MCP Servers) adds asset/mesh/playtest tools.',
    );
  }
  lines.push(
    '',
    '## Project memory (pronesia tools)',
    '- The project documents below are the user\'s rules and design. Follow them in every task without being reminded; when a task touches a topic covered by a listed document, read_doc it first.',
    '- Use get_context for flow or the full checkpoint; use save_checkpoint for a longer handoff.',
    '- propose_change only when the user asks to review a change first.',
    '- Flowcharts / diagrams ("buat flow", alur, game loop, UI flow, state machine, client-server): call pronesia draw_flow — it draws on the Flow tab of the plugin. Design it like a professional game designer (start/end, decisions with Yes/No links, lanes for Player/Client/Server, data tables). Use read_flow + draw_flow mode "merge" to edit an existing board. Do not draw diagrams as ASCII text.',
  );
  if (memory.session) lines.push('', memory.session);
  if (memory.docs?.length) {
    lines.push('', '## Project documents (Docs tab)', ...memory.docs.map(d => `- ${d.name}${d.pinned ? ' (always-on rules, included below)' : ''}`));
  }
  if (memory.global) lines.push('', '## Your global rules (all places; this place\'s rules below win when they conflict)', memory.global);
  if (memory.repo?.content) lines.push('', `## ${memory.repo.file} from the Rojo project (${memory.repo.folder})`, memory.repo.content);
  for (const doc of memory.pinned || []) {
    lines.push('', `## Rules from ${doc.name} (always follow)`, doc.content);
  }
  if (skills.length) {
    lines.push('', '## Skills (use automatically — the user does not need to ask)',
      memory.nativeSkills
        ? 'Claude Code and Devin CLI: use the matching project skill before working. Other CLIs: call the pronesia tool read_skill(id) first and follow it.'
        : 'When a task matches one of these, call the pronesia tool read_skill(id) first and follow it; read_skill_file(id, path) for its reference notes. Skip skills that do not match.',
      'ProNesia skill ids start with "roblox-". The Roblox_Studio skill tool is a different set (rbx-debug, rbx-unit-test…): never pass a ProNesia id to it.',
      ...skills.map(s => `- ${s}`));
  }
  return lines.join('\n');
}
const contextArgs = new Map(); // cwd -> { studioMcp, studioId, project, app }
function writeContext(cwd, studioMcp, studioId, app, project) {
  const previous = contextArgs.get(cwd) || {};
  const args = { studioMcp, studioId: studioId ?? previous.studioId ?? null, app: app || previous.app, project: project || previous.project };
  contextArgs.set(cwd, args);
  const skills = args.app && args.project ? args.app.skills.list(args.project).filter(x => x.enabled).map(x => `${x.id}: ${shortDescription(x.description)}`) : [];
  const memory = args.app && args.project ? projectMemory(args.app, args.project) : {};
  if (args.app && args.project) memory.session = agentMemory(args.app.store, args.project);
  const enabled = args.app && args.project ? args.app.skills.list(args.project).filter(x => x.enabled) : [];
  memory.nativeSkills = enabled.length > 0;
  const autoTest = args.app?.ai?.autoTest?.() === true;
  const content = contextText(args.studioMcp, args.studioId, skills, autoTest, memory);
  for (const file of ['AGENTS.md', 'CLAUDE.md', 'GEMINI.md']) atomic(path.join(cwd, file), content);
  if (args.app && args.project) {
    writeNativeSkills(cwd, args.app, args.project, enabled);
    writeNativeSkills(cwd, args.app, args.project, enabled, '.devin');
    writeReminder(cwd, memory, enabled, autoTest);
  }
}
export function writeNativeSkills(cwd, app, project, enabled, configDir = '.claude') {
  const root = path.join(cwd, configDir, 'skills');
  fs.mkdirSync(root, { recursive: true });
  const wanted = new Set(enabled.map(s => s.id));
  for (const name of fs.readdirSync(root)) if (!wanted.has(name)) fs.rmSync(path.join(root, name), { recursive: true, force: true });
  for (const skill of enabled) {
    const dir = path.join(root, skill.id);
    try {
      atomic(path.join(dir, 'SKILL.md'), app.skills.content(project, skill.id));
      for (const ref of skill.references || []) {
        try { atomic(path.join(dir, ref), app.skills.bundledFile(skill.id, ref)); } catch { /* reference missing */ }
      }
    } catch { /* skill unreadable: the read_skill tool still works */ }
  }
}
// A short reminder Claude Code adds to every prompt (UserPromptSubmit hook), so long sessions keep the rules.
function writeReminder(cwd, memory, enabled, autoTest) {
  const lines = [
    'ProNesiaCLI rules (always apply):',
    '- For project work, refresh memory (get_context section "work"), check project_tree, then plan before changing anything. Save verified progress with remember_work; keep the reply short.',
    memory.pinned?.length ? `- Follow the project rules in CLAUDE.md (${memory.pinned.map(d => d.name).join(', ')}).` : '- Follow CLAUDE.md.',
    enabled.length ? '- Use the matching skill from .claude/skills before working (Roblox skills are installed there).' : '',
    '- Screenshots only when asked' + (autoTest ? ' or once after a visual build (Auto-test is on).' : '.'),
  ].filter(Boolean);
  atomic(path.join(cwd, '.claude', 'reminder.txt'), lines.join('\n'));
  const script = path.join(cwd, '.claude', 'remind.mjs').replaceAll('\\', '/');
  atomic(path.join(cwd, '.claude', 'remind.mjs'), "import fs from 'node:fs';\nprocess.stdout.write(fs.readFileSync(new URL('./reminder.txt', import.meta.url), 'utf8'));\n");
  const node = process.execPath.replaceAll('\\', '/');
  const settingsFile = path.join(cwd, '.claude', 'settings.json');
  let settings = {};
  try { settings = JSON.parse(fs.readFileSync(settingsFile, 'utf8')); } catch { /* new file */ }
  settings.hooks = { ...(settings.hooks || {}), UserPromptSubmit: [{ hooks: [{ type: 'command', command: `"${node}" "${script}"`, timeout: 10 }] }] };
  atomic(settingsFile, JSON.stringify(settings, null, 2));
}

export function prepareShell(app, terminal, env) {
  const cwd = path.join(app.store.project(terminal.project), 'terminal');
  fs.mkdirSync(cwd, { recursive: true });
  const mcp = { command: process.execPath, args: [mcpScript], env: {
    PRONESIA_RUN_TOKEN: env.PRONESIA_RUN_TOKEN, PRONESIA_BRIDGE_URL: env.PRONESIA_BRIDGE_URL,
  } };
  const configPath = path.join(cwd, 'pronesia.mcp.json');
  // Also wire in Roblox Studio's own MCP server (execute_luau, generate_procedural_model, insert_asset, ...) when enabled.
  const studio = robloxMcpCommand(env);
  const studioServer = studio ? { command: process.execPath, args: [studioMcpScript, studio.command, ...studio.args] } : null;
  atomic(configPath, JSON.stringify({ mcpServers: { pronesia: mcp, ...(studioServer ? { Roblox_Studio: studioServer } : {}) } }, null, 2));
  atomic(path.join(cwd, '.gemini', 'settings.json'), JSON.stringify({ mcpServers: { pronesia: { ...mcp, trust: true, timeout: 180000 },
    ...(studioServer ? { Roblox_Studio: { ...studioServer, trust: true, timeout: 600000 } } : {}) } }, null, 2));
  writeDevinMcp(cwd, { pronesia: mcp, ...(studioServer ? { Roblox_Studio: studioServer } : {}) });
  writeContext(cwd, !!studioServer, null, app, terminal.project);

  const config = app.store.config();
  const ps = [`if (Get-Module -ListAvailable PSReadLine) { Import-Module PSReadLine; Set-PSReadLineOption -HistorySavePath ${psQuote(path.join(cwd, 'powershell-history.txt'))} }`];
  const cmd = ['@echo off'];
  for (const name of CLI_NAMES) {
    let executable;
    try { executable = resolveExecutable(config.cliPaths?.[name] || name); } catch { continue; }
    let args = [...executable.prefix];
    if (name === 'claude') args.push('--mcp-config', configPath, '--allowedTools', 'mcp__pronesia', ...(studioServer ? ['mcp__Roblox_Studio'] : []));
    if (name === 'codex') {
      for (const [key, value] of Object.entries({
        'mcp_servers.pronesia.command': process.execPath, 'mcp_servers.pronesia.args': [mcpScript],
        'mcp_servers.pronesia.env_vars': ['PRONESIA_RUN_TOKEN', 'PRONESIA_BRIDGE_URL'],
        'mcp_servers.pronesia.tool_timeout_sec': 180,
        ...(studioServer ? { 'mcp_servers.Roblox_Studio.command': studioServer.command, 'mcp_servers.Roblox_Studio.args': studioServer.args,
          'mcp_servers.Roblox_Studio.tool_timeout_sec': 600 } : {}),
      })) args.push('-c', `${key}=${tomlLiteral(value)}`);
    }
    // TOML literal values avoid embedded double quotes lost by Windows PowerShell 5 native argument passing.
    ps.push(`function global:${name} { $pronesiaArguments = @(${args.map(psQuote).join(',')}); & ${psQuote(executable.command)} @pronesiaArguments @args }`);
    // doskey macros apply only to this interactive CMD session.
    cmd.push(`doskey ${name}=${[executable.command, ...args].map(batchQuote).join(' ')} $*`);
  }
  // Compact colored prompt (folder name + chevron) that matches the panel theme.
  ps.push("function global:prompt { $e = [char]27; $n = Split-Path (Get-Location).Path -Leaf; if (-not $n) { $n = (Get-Location).Path }; \"$e[38;2;110;175;255m$n$e[0m $e[38;2;125;140;180m>$e[0m \" }");
  cmd.push('prompt $E[38;2;110;175;255m$P$E[38;2;125;140;180m$G$E[0m$S');
  ps.push("Write-Host 'ProNesiaCLI terminal ready. Type claude, codex, gemini, devin, or any shell command.'");
  ps.push("Write-Host 'Continue this map''s last AI chat: claude --continue   |   codex resume --last   |   devin --continue' -ForegroundColor DarkGray");
  cmd.push('echo ProNesiaCLI terminal ready. Type claude, codex, gemini, devin, or any shell command.');
  cmd.push("echo Continue this map's last AI chat: claude --continue   ^|   codex resume --last   ^|   devin --continue");
  const psFile = path.join(cwd, 'start-session.ps1'); const cmdFile = path.join(cwd, 'start-session.cmd');
  atomic(psFile, ps.join('\r\n')); atomic(cmdFile, cmd.join('\r\n'));
  const windows = process.env.SystemRoot || 'C:\\Windows';
  const shellPath = terminal.shell === 'cmd' ? path.join(windows, 'System32', 'cmd.exe') : path.join(windows, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  const command = terminal.shell === 'cmd' ? `"${shellPath}" /Q /K "${cmdFile}"` : `"${shellPath}" -NoLogo -NoExit -File "${psFile}"`;
  return { cwd, command, studioMcp: !!studioServer, helperShell: path.join(windows, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe') };
}
export class Terminals {
  constructor(app, options = {}) { this.app = app; this.items = new Map(); this.spawn = options.spawn || spawn; }
  open(project, session, shell = 'powershell', columns = 100, rows = 30) {
    check(process.platform === 'win32', 'Interactive terminal currently requires Windows 10 1809 or newer');
    check(['powershell', 'cmd'].includes(shell), 'Select powershell or cmd');
    this.app.session(project, session);
    const existing = [...this.items.values()].find(t => t.project === project && t.session === session && t.status !== 'closed');
    if (existing) return this.snapshot(existing);
    const key = id(); const token = crypto.randomBytes(32).toString('hex');
    const terminal = { id: key, project, session, shell, status: 'starting', error: null, pid: null, ready: false };
    const run = { id: key, project, session, status: 'running', provider: 'terminal' }; terminal.run = run;
    this.app.tokens.set(token, run); terminal.token = token;
    terminal.screen = new VTScreen(this.dimension(columns, 40, 180), this.dimension(rows, 10, 60), data => this.raw(terminal, data));
    const env = { ...process.env, PRONESIA_RUN_TOKEN: token, PRONESIA_BRIDGE_URL: this.app.url, TERM: 'xterm-256color' };
    const spec = prepareShell(this.app, terminal, env); terminal.cwd = spec.cwd;
    // Show the end of this map's previous terminal session above the new prompt.
    try {
      const saved = JSON.parse(fs.readFileSync(path.join(spec.cwd, 'last-session.json'), 'utf8'));
      if (Array.isArray(saved.lines) && saved.lines.length) {
        terminal.screen.history.push(`── previous session · ${String(saved.at).slice(0, 16).replace('T', ' ')} ──`, ...saved.lines.slice(-300).map(String), '── new session ──', '');
      }
    } catch { /* first session for this map */ }
    // Look up this place's Studio instance in the background and hand the id to the CLIs (saves a tool call per session).
    if (spec.studioMcp && this.app.ai?.studio) {
      const label = this.app.sessions.get(project)?.label;
      void this.app.ai.studio.studioId([project.replace(/^place_/, ''), label]).then(id => writeContext(spec.cwd, true, id, this.app, project)).catch(() => {});
    }
    const child = this.spawn(spec.helperShell, ['-NoLogo', '-NoProfile', '-NonInteractive', '-File', helper,
      '-CommandBase64', Buffer.from(spec.command).toString('base64'), '-WorkingDirectory', spec.cwd,
      '-Columns', String(terminal.screen.columns), '-Rows', String(terminal.screen.rows)], { cwd: spec.cwd, env, windowsHide: true, shell: false });
    terminal.child = child; this.items.set(key, terminal);
    let buffer = ''; const decoder = new StringDecoder('utf8'); const outputDecoder = new StringDecoder('utf8');
    child.stdout.on('data', bytes => {
      buffer += decoder.write(bytes);
      let end;
      while ((end = buffer.indexOf('\n')) !== -1) {
        const line = buffer.slice(0, end).trim(); buffer = buffer.slice(end + 1);
        if (!line) continue;
        try {
          const event = JSON.parse(line);
          if (event.type === 'data') terminal.screen.write(outputDecoder.write(Buffer.from(event.data, 'base64')));
          if (event.type === 'ready') { terminal.ready = true; terminal.status = 'running'; terminal.pid = event.pid; }
          if (event.type === 'error') { terminal.error = event.message; terminal.screen.write('\r\n[terminal error] ' + event.message + '\r\n'); }
          if (event.type === 'exit') terminal.exitCode = event.code;
        } catch { terminal.screen.write(line + '\r\n'); }
      }
      if (buffer.length > 1000000) buffer = '';
      this.app.wake?.();
    });
    child.stderr.on('data', bytes => { terminal.error = bytes.toString('utf8').slice(0, 2000); terminal.screen.write('\r\n' + terminal.error + '\r\n'); });
    child.stdin.on('error', () => {});
    child.on('error', error => { terminal.error = error.message; terminal.screen.write('\r\n' + error.message); this.finish(terminal); });
    child.on('close', code => { terminal.screen.write(outputDecoder.end()); terminal.exitCode ??= code; this.finish(terminal); });
    this.app.store.journal(project, { kind: 'terminal', summary: `Opened ${shell} session` });
    // Reclaim old closed screen buffers without touching persisted project files.
    for (const [oldKey, old] of this.items) if (this.items.size > 30 && old.status === 'closed') this.items.delete(oldKey);
    return this.snapshot(terminal);
  }
  dimension(value, min, max) { return Math.max(min, Math.min(max, Math.floor(Number(value) || min))); }
  get(project, session, key) {
    const terminal = this.items.get(key);
    check(terminal?.project === project && terminal.session === session, 'Terminal session not found'); return terminal;
  }
  raw(terminal, value) {
    if (!terminal.child?.stdin.destroyed) terminal.child?.stdin.write(JSON.stringify({ input: Buffer.from(value).toString('base64') }) + '\n');
  }
  // Waits briefly for the echo so one request both sends keys and returns the updated screen.
  async input(project, session, key, value, after, view) {
    const terminal = this.get(project, session, key); check(terminal.status === 'running', 'Terminal is not running');
    text(value, 50000);
    if (value === '\x03' && terminal.screen.win32Input) value = '\x1b[67;46;3;1;8;1_\x1b[67;46;3;0;8;1_';
    const before = terminal.screen.revision;
    this.raw(terminal, value);
    if (after === undefined) return { sent: true };
    const end = Date.now() + 120;
    while (Date.now() < end && terminal.screen.revision === before && terminal.status === 'running') await new Promise(resolve => setTimeout(resolve, 10));
    if (terminal.screen.revision !== before) await new Promise(resolve => setTimeout(resolve, 15));
    return { sent: true, ...this.snapshot(terminal, after, view) };
  }
  // Chat box: sends one whole message (multi-line allowed) and then Enter, and keeps it in this place's history.
  async submit(project, session, key, value, { enter = true, remember = true } = {}) {
    const terminal = this.get(project, session, key); check(terminal.status === 'running', 'Terminal is not running');
    text(value, 50000); check(String(value).trim(), 'Type a message first');
    this.raw(terminal, pasteSequence(value, terminal.screen.bracketedPaste));
    // TUIs read a fast Enter right after a paste as part of the paste, so it follows a moment later.
    if (enter) { await new Promise(resolve => setTimeout(resolve, terminal.screen.bracketedPaste ? 80 : 20)); this.raw(terminal, '\r'); }
    if (remember) this.app.store.update(project, s => { s.terminalHistory = pushHistory(s.terminalHistory, value); });
    return { sent: true, bracketed: terminal.screen.bracketedPaste, history: remember ? this.history(project).length : undefined };
  }
  history(project) { const rows = this.app.store.state(project).terminalHistory; return Array.isArray(rows) ? rows : []; }
  clearHistory(project) { this.app.store.update(project, s => { s.terminalHistory = []; }); return { history: [] }; }
  // Detected CLI (from the end of the screen) and the editable "/" command lists.
  commands(project, session, key) {
    let cli = 'shell';
    if (key) {
      const terminal = this.get(project, session, key);
      cli = detectCli(terminal.screen.snapshot().text, !!terminal.screen.alternate);
    }
    return { cli, labels: CLI_LABELS, commands: cliCommands(this.app.store.config()) };
  }
  saveCommands(cli, list) {
    check(CLI_IDS.includes(cli), 'Unknown CLI');
    const clean = cleanCliCommands(list);
    const config = this.app.store.config(); config.terminalCommands ||= {};
    if (clean.length) config.terminalCommands[cli] = clean; else delete config.terminalCommands[cli];
    this.app.store.saveConfig(config);
    return { cli, commands: cliCommands(config)[cli] };
  }
  resize(project, session, key, columns, rows) {
    const terminal = this.get(project, session, key); check(terminal.status !== 'closed', 'Terminal is closed');
    columns = this.dimension(columns, 40, 180); rows = this.dimension(rows, 10, 60);
    if (columns === terminal.screen.columns && rows === terminal.screen.rows) return { resized: false };
    terminal.screen.resize(columns, rows);
    terminal.child.stdin.write(JSON.stringify({ columns, rows }) + '\n'); return { resized: true };
  }
  // `view` = { have, epoch } asks for the incremental line format; otherwise the legacy full-text format.
  snapshot(terminal, after = -1, view = null) {
    const unchanged = terminal.screen.revision === Number(after);
    let snapshot;
    if (view && typeof view === 'object') {
      snapshot = unchanged ? { format: 'lines', revision: terminal.screen.revision, columns: terminal.screen.columns, rows: terminal.screen.rows, unchanged: true }
        : terminal.screen.delta(view.have, view.epoch);
    } else {
      snapshot = terminal.screen.snapshot();
      if (unchanged) delete snapshot.text;
    }
    return { ...snapshot, id: terminal.id, shell: terminal.shell, status: terminal.status, cwd: terminal.cwd, error: terminal.error, exitCode: terminal.exitCode };
  }
  // Keeps the end of the transcript per map so it is still there after closing and reopening the map.
  saveTranscript(terminal) {
    if (!terminal.cwd || !terminal.screen) return;
    try {
      const screen = terminal.screen;
      const plain = line => (Array.isArray(line) ? line.map(s => s[0]).join('') : String(line)).trimEnd();
      const visible = (screen.alternate ? screen.alternate.lines : screen.lines).map(line => plain(screen.encode(line)));
      while (visible.length && visible.at(-1) === '') visible.pop();
      const lines = [...screen.history.map(plain), ...visible].filter(line => !line.startsWith('── ')).slice(-300);
      if (lines.some(line => line.trim())) atomic(path.join(terminal.cwd, 'last-session.json'), JSON.stringify({ at: new Date().toISOString(), shell: terminal.shell, lines }));
    } catch { /* best effort */ }
  }
  finish(terminal) {
    this.saveTranscript(terminal);
    if (terminal.status === 'closed') return;
    terminal.status = 'closed'; terminal.run.status = 'completed'; this.app.tokens.delete(terminal.token); this.app.wake?.();
    this.app.store.journal(terminal.project, { kind: 'terminal', summary: `Closed ${terminal.shell} session`, exitCode: terminal.exitCode });
  }
  close(terminal) {
    this.finish(terminal);
    if (terminal.child?.pid) {
      terminal.child.stdin.end();
      const fallback = setTimeout(() => terminal.child.kill(), 3000); fallback.unref();
      terminal.child.once('close', () => clearTimeout(fallback));
    }
  }
  closeSession(project, session) { for (const t of this.items.values()) if (t.project === project && (!session || t.session === session) && t.status !== 'closed') this.close(t); }
}

// Rewrites the CLI instruction files of a project after skills, docs or rules change.
export function refreshContext(app, project) {
  // Without a project (for example the global rules changed): rewrite the context files of every terminal.
  for (const [cwd, args] of contextArgs) if (project === undefined ? args.project : args.project === project) writeContext(cwd, args.studioMcp, args.studioId, app, args.project);
}

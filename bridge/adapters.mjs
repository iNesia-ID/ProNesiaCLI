import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { atomic, check, text } from './store.mjs';

const mcpScript = fileURLToPath(new URL('./mcp.mjs', import.meta.url));
export const CLI_NAMES = ['codex', 'claude', 'gemini', 'devin'];
export function writeDevinMcp(cwd, mcpServers) {
  atomic(path.join(cwd, '.devin', 'mcp_config.local.json'), JSON.stringify({ mcpServers }, null, 2));
}
export function resolveExecutable(executable) {
  text(executable, 2000);
  let resolved = executable;
  if (!path.isAbsolute(resolved)) {
    check(/^[\w.-]+$/.test(resolved), 'Choose an executable path, not a shell command');
    const result = spawnSync(process.platform === 'win32' ? 'where.exe' : 'which', [resolved], { encoding: 'utf8', windowsHide: true, timeout: 3000 });
    resolved = result.stdout?.trim().split(/\r?\n/).find(p => /\.(exe|cmd)$/i.test(p) || process.platform !== 'win32');
  }
  check(resolved && fs.existsSync(resolved), `CLI not found: ${executable}`);
  if (/\.cmd$/i.test(resolved)) {
    // Resolve standard npm launchers without invoking cmd.exe or interpolating prompts in a shell.
    const shim = fs.readFileSync(resolved, 'utf8');
    const match = shim.match(/"%~?dp0%[\\/]([^"\r\n]+?\.(?:js|cjs|mjs))"/i);
    check(match, 'Only standard npm .cmd wrappers are supported; choose a native .exe otherwise');
    const script = path.resolve(path.dirname(resolved), match[1]);
    check(script.startsWith(path.dirname(resolved) + path.sep) && fs.existsSync(script), 'Invalid npm wrapper target');
    return { command: process.execPath, prefix: [script], path: resolved };
  }
  check(process.platform !== 'win32' || /\.exe$/i.test(resolved), 'Select a .exe or npm .cmd CLI');
  return { command: resolved, prefix: [], path: resolved };
}
export function detect(config) {
  return [...CLI_NAMES, ...(config.custom ? ['custom'] : [])].map(name => {
    const executable = name === 'custom' ? config.custom.executable : config.cliPaths?.[name] || name;
    try { return { id: name, available: true, path: resolveExecutable(executable).path }; }
    catch (e) { return { id: name, available: false, error: e.message }; }
  });
}
export function launchSpec(name, config, cwd, env, model = '') {
  check(CLI_NAMES.includes(name) || name === 'custom', 'Unknown CLI');
  text(model, 200);
  check(!model || /^[a-zA-Z0-9][a-zA-Z0-9._:/-]*$/.test(model), 'Model must be an identifier, not command-line flags');
  const executable = name === 'custom' ? config.custom?.executable : config.cliPaths?.[name] || name;
  check(executable, 'Configure Custom CLI first');
  const resolved = resolveExecutable(executable);
  const mcp = { command: process.execPath, args: [mcpScript], env: {
    PRONESIA_RUN_TOKEN: env.PRONESIA_RUN_TOKEN, PRONESIA_BRIDGE_URL: env.PRONESIA_BRIDGE_URL,
  } };
  let args;
  if (name === 'codex') {
    const overrides = {
      'mcp_servers.pronesia.command': process.execPath,
      'mcp_servers.pronesia.args': [mcpScript],
      'mcp_servers.pronesia.env_vars': ['PRONESIA_RUN_TOKEN', 'PRONESIA_BRIDGE_URL'],
      'mcp_servers.pronesia.tool_timeout_sec': 180,
    };
    args = ['exec', '--json', '--skip-git-repo-check', '--sandbox', 'workspace-write'];
    for (const [key, value] of Object.entries(overrides)) args.push('-c', `${key}=${JSON.stringify(value)}`);
    if (model) args.push('--model', model);
    args.push('-');
  } else if (name === 'claude') {
    const file = path.join(cwd, 'pronesia.mcp.json');
    atomic(file, JSON.stringify({ mcpServers: { pronesia: mcp } }, null, 2));
    args = ['--print', '--verbose', '--output-format', 'stream-json', '--mcp-config', file,
      '--allowedTools', 'mcp__pronesia__*'];
    if (model) args.push('--model', model);
  } else if (name === 'gemini') {
    atomic(path.join(cwd, '.gemini', 'settings.json'), JSON.stringify({ mcpServers: { pronesia: { ...mcp, trust: true, timeout: 180000 } } }, null, 2));
    args = ['--prompt', 'Use the task and project context provided on stdin.', '--output-format', 'stream-json'];
    if (model) args.push('--model', model);
  } else if (name === 'devin') {
    writeDevinMcp(cwd, { pronesia: mcp });
    // This cwd is a private run directory created by the bridge, not a user repository.
    args = ['--print', '--respect-workspace-trust', 'false', '--prompt-file', path.join(cwd, 'prompt.md')];
    if (model) args.push('--model', model);
  } else {
    check(Array.isArray(config.custom.args) && config.custom.args.every(a => typeof a === 'string'), 'Custom args must be an array of strings');
    args = config.custom.args;
    // Custom executables receive stdin and MCP environment variables; their MCP setup is user-defined.
  }
  return { command: resolved.command, args: [...resolved.prefix, ...args], cwd, env, windowsHide: true, shell: false };
}
export function decodeEvent(provider, line) {
  if (provider === 'devin') return { kind: 'assistant', text: line };
  let event;
  try { event = JSON.parse(line); } catch { return { kind: 'log', text: line.slice(0, 12000) }; }
  if (provider === 'codex') {
    if (event.type === 'item.completed' && event.item?.type === 'agent_message') return { kind: 'assistant', text: event.item.text };
    if (event.type === 'turn.completed') return { kind: 'usage', usage: event.usage };
    if (event.type === 'error' || event.type === 'turn.failed') return { kind: 'error', text: event.message || event.error?.message || JSON.stringify(event) };
  }
  if (provider === 'claude') {
    if (event.type === 'assistant') return { kind: 'assistant', text: (event.message?.content || []).filter(c => c.type === 'text').map(c => c.text).join('\n') };
    if (event.type === 'result') return { kind: 'result', text: event.result || '', usage: event.usage, cost: event.total_cost_usd, failed: !!event.is_error };
  }
  if (provider === 'gemini') {
    if (event.type === 'message' && event.role === 'assistant') return { kind: 'assistant', text: event.content || '' };
    if (event.type === 'result') return { kind: 'result', usage: event.stats, failed: event.status === 'error', text: event.error?.message || '' };
  }
  return { kind: event.type === 'error' ? 'error' : 'event', text: JSON.stringify(event).slice(0, 12000) };
}

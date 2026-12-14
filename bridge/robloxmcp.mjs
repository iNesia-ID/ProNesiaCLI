import { explainStudioError } from './studio-diagnostics.mjs';
// robloxmcp.mjs
// Klien MCP bawaan Roblox Studio untuk tool edit, playtest, dan screenshot.
// Server Studio harus diaktifkan pengguna; koneksi gagal harus dilaporkan ke pemanggil.

// Client for Roblox Studio's built-in MCP server (Assistant > Manage MCP Servers > "Enable Studio as MCP server").
// Gives the built-in AI agent the official Studio tools: execute_luau, generate_procedural_model, insert_asset,
// multi_edit, search_game_tree, screen_capture, start_stop_play, get_console_output, ...
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import readline from 'node:readline';

export const SCRIPT_READ_RANGE_RULE = 'For a line range, set should_read_entire_file to false. To read the whole script, omit both line bounds.';

export function normalizeStudioToolArgs(name, args) {
  if (['script_read', 'roblox_script_read'].includes(name) && args?.should_read_entire_file !== false &&
      (args?.start_line_one_indexed !== undefined || args?.end_line_one_indexed_inclusive !== undefined)) {
    return { ...args, should_read_entire_file: false };
  }
  return args;
}

export function robloxMcpCommand(env = process.env) {
  if (env.PRONESIA_ROBLOX_MCP_COMMAND) return { command: env.PRONESIA_ROBLOX_MCP_COMMAND, args: JSON.parse(env.PRONESIA_ROBLOX_MCP_ARGS || '[]') };
  if (process.platform !== 'win32' || !env.LOCALAPPDATA) return null;
  const bat = path.join(env.LOCALAPPDATA, 'Roblox', 'mcp.bat');
  if (!fs.existsSync(bat)) return null;
  return { command: path.join(env.SystemRoot || 'C:\\Windows', 'System32', 'cmd.exe'), args: ['/c', bat], bat };
}

export class RobloxMCP {
  constructor(options = {}) { this.spawn = options.spawn || spawn; this.child = null; this.pending = new Map(); this.nextId = 1; this.tools = null; }
  available() { return !!robloxMcpCommand(); }

  async start() {
    if (this.child && this.ready) return this.ready;
    const spec = robloxMcpCommand();
    if (!spec) throw new Error('Roblox Studio MCP is not set up. In Studio: Assistant > ... > Manage MCP Servers > Enable Studio as MCP server.');
    const child = this.spawn(spec.command, spec.args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    this.child = child; this.tools = null;
    readline.createInterface({ input: child.stdout }).on('line', line => {
      let message; try { message = JSON.parse(line); } catch { return; }
      const waiter = message.id !== undefined && this.pending.get(message.id);
      if (!waiter) return;
      this.pending.delete(message.id); clearTimeout(waiter.timer);
      if (message.error) waiter.reject(new Error(message.error.message || 'Roblox Studio MCP error')); else waiter.resolve(message.result);
    });
    child.stderr.on('data', () => {});
    child.stdin.on('error', () => {});
    const reset = error => {
      if (this.child !== child) return;
      this.child = null; this.ready = null; this.tools = null;
      for (const waiter of this.pending.values()) { clearTimeout(waiter.timer); waiter.reject(error || new Error('Roblox Studio MCP stopped')); }
      this.pending.clear();
    };
    child.on('exit', () => reset()); child.on('error', reset);
    this.ready = (async () => {
      await this.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'ProNesiaCLI', version: '0.5.8' } }, 30000);
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n');
    })();
    this.ready.catch(reset);
    return this.ready;
  }
  rpc(method, params, timeout = 180000) {
    return new Promise((resolve, reject) => {
      if (!this.child) { reject(new Error('Roblox Studio MCP is not running')); return; }
      const id = this.nextId++;
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`Roblox Studio MCP timed out on ${method}`)); }, timeout);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    });
  }
  async listTools() {
    await this.start();
    if (!this.tools) this.tools = (await this.rpc('tools/list', {}, 30000)).tools || [];
    return this.tools;
  }
  // Text plus any images (e.g. screen_capture) from an MCP tool result.
  async callRich(name, args) {
    await this.start();
    const images = [];
    try {
      const result = await this.rpc('tools/call', { name, arguments: normalizeStudioToolArgs(name, args) || {} });
      const parts = [];
      for (const c of result?.content || []) {
        if (c.type === 'text') parts.push(c.text);
        else if (c.type === 'image' && typeof c.data === 'string') { images.push({ mimeType: c.mimeType || 'image/png', data: c.data }); parts.push('[screenshot attached]'); }
        else parts.push(`[${c.type}]`);
      }
      const text = parts.join('\n') || JSON.stringify(result?.structuredContent ?? '');
      if (result?.isError) throw new Error(explainStudioError(text || 'Roblox Studio tool failed'));
      return { text, images };
    } catch (error) {
      const limit = name === 'subagent' && /(?:^|:\d+:)\s*Subagent encountered an error:\s*token_limit(?:\s+Partial result:\s*([\s\S]*))?\s*$/i.exec(error.message);
      if (!limit) throw error;
      const next = 'Continue the remaining work with smaller, focused requests or use direct Studio tools. Do not repeat the same delegation.';
      const partial = limit[1]?.trim();
      if (!partial) throw new Error(`Roblox subagent reached its token limit without returning a partial result. ${next}`);
      return { text: `Roblox subagent reached its token limit. The result below is incomplete. ${next}\n\nPartial result:\n${partial}`, images };
    }
  }
  async call(name, args) { return (await this.callRich(name, args)).text; }
  // Studio instance whose name matches this project (place id or place name); falls back to the only/first one.
  forgetStudio() { this.studioCache = null; }
  async studioId(hints) {
    if (this.studioCache && Date.now() - this.studioCache.at < 60000 && this.studioCache.key === hints.join('|')) return this.studioCache.id;
    const raw = await this.call('list_roblox_studios', {});
    let studios = [];
    try { studios = JSON.parse(raw).studios || []; } catch { /* unexpected format */ }
    if (!studios.length) throw new Error('No Roblox Studio instance is connected to the Studio MCP server. Open your place and enable "Studio as MCP server".');
    const match = studios.find(s => hints.some(h => h && String(s.name || '').includes(h))) || studios[0];
    this.studioCache = { id: match.id, at: Date.now(), key: hints.join('|') };
    return match.id;
  }
  stop() { if (this.child) { try { this.child.kill(); } catch { /* ignore */ } } this.child = null; this.ready = null; }
}

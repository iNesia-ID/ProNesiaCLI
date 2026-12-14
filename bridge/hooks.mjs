// hooks.mjs
// Per-place hooks: "when X happens, run Y". Stored locally in projects/<place>/hooks.json and deliberately NOT synced to the
// map, so a place from someone else (Team Create, a .rbxl file) can never run commands on this PC.
//
// Events:
//   before_tool  before an agent tool runs. Can block: Luau `return false, "reason"`, or a PC command exiting with code 2.
//   after_change after a tool that changes the place succeeded (run_luau, an applied script edit, a writing Roblox tool).
//                Its output is appended to the tool result so the AI can fix things (for example Selene warnings).
//   answer_done  after an answer in the AI tab finished. Its output is shown as a note in the chat.
// Actions:
//   luau     runs in Studio (edit DataModel) with a `hook` table holding event, tool, args and path.
//   command  runs on the PC (cmd.exe on Windows) with the hook data as JSON on stdin and PRONESIA_HOOK_* variables.
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { atomic, readJSON, check, id } from './store.mjs';

export const HOOK_EVENTS = ['before_tool', 'after_change', 'answer_done'];
export const HOOK_ACTIONS = ['luau', 'command'];
export const MAX_HOOKS = 30;
const OUTPUT_LIMIT = 4000;
const DEFAULT_TIMEOUT = 30;

// "propose_change, roblox_*" → matches tool names. Empty = every tool that changes the place (the gated ones); "*" = every tool.
export function toolPattern(value) {
  const parts = String(value || '').split(/[\s,]+/).filter(Boolean);
  if (!parts.length) return (_, changing) => changing === true;
  const tests = parts.map(part => new RegExp(`^${part.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*')}$`, 'i'));
  return name => tests.some(test => test.test(String(name || '')));
}

export function cleanHook(raw, index = 0) {
  check(raw && typeof raw === 'object' && !Array.isArray(raw), 'Each hook must be an object');
  const name = String(raw.name || '').replace(/\s+/g, ' ').trim().slice(0, 60) || `Hook ${index + 1}`;
  check(HOOK_EVENTS.includes(raw.event), `Hook "${name}": event must be ${HOOK_EVENTS.join(', ')}`);
  check(HOOK_ACTIONS.includes(raw.action), `Hook "${name}": action must be luau or command`);
  const tools = String(raw.tools || '').trim();
  check(tools.length <= 300 && /^[\w.*,\s-]*$/.test(tools), `Hook "${name}": tools may only hold tool names, *, commas and spaces`);
  const code = String(raw.code || ''); const command = String(raw.command || '');
  if (raw.action === 'luau') check(code.trim() && code.length <= 50000, `Hook "${name}": Luau code required (up to 50,000 characters)`);
  else check(command.trim() && command.length <= 2000 && !/[\r\n]/.test(command), `Hook "${name}": one command line required (up to 2,000 characters)`);
  const timeout = Math.round(Number(raw.timeout) || DEFAULT_TIMEOUT);
  check(timeout >= 1 && timeout <= 120, `Hook "${name}": timeout must be 1-120 seconds`);
  const hookId = typeof raw.id === 'string' && /^[\w-]{1,60}$/.test(raw.id) ? raw.id : id();
  return { id: hookId, name, event: raw.event, tools, action: raw.action,
    ...(raw.action === 'luau' ? { code } : { command: command.trim() }), timeout, enabled: raw.enabled !== false };
}

// A Luau long string that is safe for any text: [==[ ... ]==] with a level that does not occur in the text.
export function luauLongString(value) {
  let level = 0;
  while (value.includes(`]${'='.repeat(level)}]`)) level++;
  const eq = '='.repeat(level);
  return `[${eq}[${value}]${eq}]`;
}
const cap = (value, max = OUTPUT_LIMIT) => { const s = String(value ?? ''); return s.length > max ? `${s.slice(0, max)}\n…(truncated)` : s; };
function jsonArgs(args) {
  let json = '';
  try { json = JSON.stringify(args ?? {}); } catch { json = '{}'; }
  // Large Luau code does not need to reach every hook in full.
  return json.length > 20000 ? JSON.stringify({ truncated: true, preview: json.slice(0, 20000) }) : json;
}
// The path a tool touches, when the tool names one (propose_change, read_script, multi_edit…).
export function targetPath(args = {}) {
  if (Array.isArray(args.path)) return args.path.map(String).join('/');
  if (Array.isArray(args.parent) && typeof args.name === 'string') return [...args.parent.map(String), args.name].join('/');
  if (typeof args.path === 'string') return args.path;
  if (typeof args.docName === 'string') return `docs/${args.docName}`;
  return '';
}

export class Hooks {
  constructor(app, options = {}) { this.app = app; this.spawn = options.spawn || spawn; }
  file(project) { return path.join(this.app.store.project(project), 'hooks.json'); }
  list(project) {
    const raw = readJSON(this.file(project), { hooks: [] }).hooks;
    const out = [];
    for (const [index, hook] of (Array.isArray(raw) ? raw : []).entries()) { try { out.push(cleanHook(hook, index)); } catch { /* broken entry: skipped */ } }
    return out;
  }
  save(project, hooks) {
    // Luau sends an empty table as [] or {}.
    if (hooks && typeof hooks === 'object' && !Array.isArray(hooks) && !Object.keys(hooks).length) hooks = [];
    check(Array.isArray(hooks), 'Hooks must be a list');
    check(hooks.length <= MAX_HOOKS, `Up to ${MAX_HOOKS} hooks per place`);
    const clean = hooks.map((hook, index) => cleanHook(hook, index));
    const ids = new Set();
    for (const hook of clean) { if (ids.has(hook.id)) hook.id = id(); ids.add(hook.id); }
    atomic(this.file(project), JSON.stringify({ hooks: clean }, null, 2));
    return { hooks: clean };
  }
  // Working folder for PC commands: this place's Rojo folder when set (so StyLua/Selene read the repo config), else the place data folder.
  cwd(project) {
    const rojo = this.app.store.state(project).rojoFolder;
    if (typeof rojo === 'string' && rojo && fs.existsSync(rojo) && fs.statSync(rojo).isDirectory()) return rojo;
    return this.app.store.project(project);
  }
  matching(project, event, tool, changing = false) {
    return this.list(project).filter(hook => hook.enabled && hook.event === event && (event === 'answer_done' || toolPattern(hook.tools)(tool, changing)));
  }
  // ctx: { session, tool, args, changing, answer, chatId }. Result: { blocked, reason, notes: [{ hook, ok, text }] }.
  async run(project, event, ctx = {}) {
    const result = { blocked: false, reason: '', notes: [] };
    for (const hook of this.matching(project, event, ctx.tool, ctx.changing === true)) {
      let outcome;
      try { outcome = hook.action === 'luau' ? await this.runLuau(project, hook, event, ctx) : await this.runCommand(project, hook, event, ctx); }
      catch (error) { outcome = { ok: false, text: `Hook error: ${error.message}` }; }
      const note = { hook: hook.name, ok: outcome.ok, text: cap(outcome.text) };
      result.notes.push(note);
      if (event === 'before_tool' && outcome.block) {
        result.blocked = true;
        result.reason = outcome.reason || `Blocked by hook "${hook.name}"`;
        break;
      }
    }
    return result;
  }
  // Runs one hook (saved or still being edited) with sample data, from the Test button in Settings. Never blocks anything.
  async test(project, session, raw) {
    const hook = cleanHook(raw);
    const tool = String(hook.tools || '').split(/[\s,]+/).find(part => part && !part.includes('*')) || 'run_luau';
    const ctx = { session, tool, args: { code: 'print("ProNesiaCLI hook test")' }, changing: true, answer: 'Hook test answer.', chatId: 'test' };
    const started = Date.now();
    let outcome;
    try { outcome = hook.action === 'luau' ? await this.runLuau(project, hook, hook.event, ctx) : await this.runCommand(project, hook, hook.event, ctx); }
    catch (error) { outcome = { ok: false, text: `Hook error: ${error.message}` }; }
    return { ok: outcome.ok, blocks: outcome.block === true && hook.event === 'before_tool', reason: outcome.reason || '', output: cap(outcome.text), tool, ms: Date.now() - started };
  }
  payload(project, event, ctx) {
    return { event, place: project, tool: ctx.tool || '', path: targetPath(ctx.args), args: JSON.parse(jsonArgs(ctx.args)),
      ...(event === 'answer_done' ? { answer: cap(ctx.answer || '', 8000), chatId: ctx.chatId || '' } : {}) };
  }
  async runLuau(project, hook, event, ctx) {
    check(ctx.session, 'Studio is not connected, so the Luau hook could not run');
    const data = JSON.stringify(this.payload(project, event, ctx));
    const code = `local hook = game:GetService("HttpService"):JSONDecode(${luauLongString(data)})\nreturn (function(hook)\n${hook.code}\nend)(hook)`;
    const run = this.app.command(project, ctx.session, 'execute_luau', { code, noUndo: true });
    const timer = new Promise((_, reject) => { const t = setTimeout(() => reject(new Error(`timed out after ${hook.timeout} s`)), hook.timeout * 1000); t.unref?.(); });
    const value = await Promise.race([run, timer]);
    const output = String(value?.output || '').trim();
    const returned = String(value?.returned || '').trim();
    // `return false, "reason"` blocks (before_tool only); any other value is just a note.
    if (/^false(,|$)/.test(returned)) {
      const reason = returned.replace(/^false,?\s*/, '').trim();
      return { ok: true, block: true, reason: reason || `Blocked by hook "${hook.name}"`, text: [reason, output].filter(Boolean).join('\n') };
    }
    return { ok: true, text: [output, returned && returned !== 'nil' && returned !== 'true' ? returned : ''].filter(Boolean).join('\n') };
  }
  runCommand(project, hook, event, ctx) {
    const payload = this.payload(project, event, ctx);
    const env = { ...process.env, PRONESIA_HOOK_EVENT: event, PRONESIA_HOOK_TOOL: payload.tool, PRONESIA_HOOK_PATH: payload.path,
      PRONESIA_PLACE: project, PRONESIA_HOOK_NAME: hook.name };
    // The CLI run token is not passed on to hook commands.
    delete env.PRONESIA_RUN_TOKEN;
    return new Promise(resolve => {
      let child;
      try {
        child = this.spawn(hook.command, { shell: true, cwd: this.cwd(project), env, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
      } catch (error) { resolve({ ok: false, text: `Could not start: ${error.message}` }); return; }
      let stdout = ''; let stderr = ''; let done = false;
      const finish = value => { if (done) return; done = true; clearTimeout(timer); resolve(value); };
      const timer = setTimeout(() => {
        if (process.platform === 'win32' && child.pid) {
          const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
          killer.on('error', () => child.kill());
        } else child.kill('SIGTERM');
        finish({ ok: false, text: `Timed out after ${hook.timeout} s${stdout || stderr ? `\n${cap(stdout + stderr)}` : ''}` });
      }, hook.timeout * 1000);
      timer.unref?.();
      child.stdout?.on('data', chunk => { if (stdout.length < 100000) stdout += chunk; });
      child.stderr?.on('data', chunk => { if (stderr.length < 100000) stderr += chunk; });
      child.on('error', error => finish({ ok: false, text: `Could not start: ${error.message}` }));
      child.on('close', code => {
        const out = [stdout.trim(), stderr.trim()].filter(Boolean).join('\n');
        // Same convention as Claude Code hooks: 0 = continue, 2 = block (reason from stderr), anything else = warning only.
        if (code === 2) finish({ ok: true, block: true, reason: cap(stderr.trim() || stdout.trim() || `Blocked by hook "${hook.name}"`, 1000), text: out });
        else finish({ ok: code === 0, text: code === 0 ? out : `Exit code ${code}${out ? `\n${out}` : ''}` });
      });
      child.stdin?.on('error', () => {});
      child.stdin?.end(JSON.stringify(payload));
    });
  }
}

// Hook notes as text, appended to a tool result or shown in the chat.
export function hookNotes(notes) {
  return notes.filter(note => note.text || !note.ok).map(note => `[hook ${note.hook}${note.ok ? '' : ', failed'}] ${note.text || '(no output)'}`).join('\n');
}

// agents.mjs
// Sub-agents: child agents with their own context, defined as Markdown files like skills.
// Built-in definitions ship in bridge/agents/*.md; the user's own live in <data>/agents/*.md (all places on this PC).
// A definition only describes the agent; the child loop itself is in ai.mjs (delegate tool).

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { atomic, readJSON, check } from './store.mjs';

export const BUNDLED_AGENTS_DIR = fileURLToPath(new URL('./agents/', import.meta.url));
export const AGENT_ACCESS = ['read', 'write'];
export const AGENT_MAX = 30000;
export const MAX_CUSTOM_AGENTS = 30;
export const DEFAULT_AGENT_STEPS = 30;
const ID = /^[a-z0-9][a-z0-9-]{0,40}$/;
// The built-in agents had English ids before they got Indonesian names. The old ids (in agents.json, old chats or a
// model that still says "explorer") keep working and always mean the built-in agent.
export const AGENT_ALIASES = Object.freeze({ explorer: 'penjelajah', reviewer: 'peninjau', builder: 'pembangun' });
const canonical = id => { const key = String(id ?? '').trim().toLowerCase(); return AGENT_ALIASES[key] || key; };

// Front matter is a few "key: value" lines (YAML subset, like SKILL.md). Values may be quoted.
export function parseAgent(content, id = '') {
  const raw = String(content ?? '');
  check(raw.length <= AGENT_MAX && !raw.includes('\0'), `An agent definition can be up to ${AGENT_MAX} characters`);
  const front = raw.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?/);
  check(front, 'Start the agent with front matter: ---, name:, description:, access:, ---');
  const fields = {};
  for (const line of front[1].split(/\r?\n/)) {
    const match = line.match(/^([a-z_]+):\s*(.*)$/i);
    if (match) fields[match[1].toLowerCase()] = match[2].trim().replace(/^(["'])(.*)\1$/, '$2');
  }
  const body = raw.slice(front[0].length).trim();
  const name = String(fields.name || '').replace(/\s+/g, ' ').trim().slice(0, 60);
  check(name, 'The agent needs a name (name: ...)');
  const description = String(fields.description || '').replace(/\s+/g, ' ').trim().slice(0, 400);
  check(description, `Agent "${name}": write one sentence about when to use it (description: ...)`);
  const access = (fields.access || 'read').toLowerCase();
  check(AGENT_ACCESS.includes(access), `Agent "${name}": access must be read or write`);
  const list = value => String(value || '').split(',').map(x => x.trim()).filter(Boolean);
  const tools = list(fields.tools || '*');
  check(tools.length <= 60 && tools.every(t => /^[\w.*-]{1,80}$/.test(t)), `Agent "${name}": tools is a comma list of tool names or patterns such as roblox_*`);
  const skills = list(fields.skills);
  check(skills.length <= 6 && skills.every(s => /^[\w-]{1,100}$/.test(s)), `Agent "${name}": skills is a comma list of up to 6 skill ids`);
  const steps = fields.steps === undefined || fields.steps === '' ? DEFAULT_AGENT_STEPS : Number(fields.steps);
  check(Number.isInteger(steps) && steps >= 1 && steps <= 60, `Agent "${name}": steps must be 1-60`);
  check(body.length >= 20, `Agent "${name}": write its instructions under the front matter`);
  return { id, name, description, access, tools, skills, steps, body };
}

// Does a tool name match the agent's tool list ("*", exact names, or globs like roblox_*)?
export function agentAllows(agent, toolName) {
  return agent.tools.some(pattern => pattern === '*' || pattern.toLowerCase() === toolName.toLowerCase()
    || (pattern.includes('*') && new RegExp(`^${pattern.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*')}$`, 'i').test(toolName)));
}

export function agentTemplate() {
  return [
    '---',
    'name: Auditor script',
    'description: Memeriksa setiap script untuk API usang (wait, spawn, delay) dan mendaftar apa yang perlu diganti.',
    'access: read',
    'tools: *',
    'skills: roblox-luau',
    'steps: 30',
    '---',
    '',
    'Kamu mengaudit script di place ini.',
    '',
    '1. Cari script dengan search_scripts (atau roblox_script_grep) untuk wait(, spawn(, delay(.',
    '2. Baca hanya baris di sekitar setiap temuan.',
    '3. Laporkan setiap temuan sebagai: path:baris, apa yang salah, penggantinya (task.wait, task.spawn, task.delay).',
    '',
  ].join('\n');
}

export class Agents {
  constructor(store) { this.store = store; this.bundledCache = null; }
  folder() { return path.join(this.store.root, 'agents'); }
  settingsFile() { return path.join(this.store.root, 'agents.json'); }
  disabled() { return new Set((readJSON(this.settingsFile(), { disabled: [] }).disabled || []).filter(x => typeof x === 'string').map(canonical)); }
  // Ids a custom agent may not use: the built-in ids and their old English aliases.
  reserved() { return new Set([...this.bundled().map(a => a.id), ...Object.keys(AGENT_ALIASES)]); }
  bundled() {
    if (this.bundledCache) return this.bundledCache;
    const rows = [];
    if (fs.existsSync(BUNDLED_AGENTS_DIR)) {
      for (const file of fs.readdirSync(BUNDLED_AGENTS_DIR).sort()) {
        const id = file.replace(/\.md$/, '');
        if (!file.endsWith('.md') || !ID.test(id)) continue;
        rows.push({ ...parseAgent(fs.readFileSync(path.join(BUNDLED_AGENTS_DIR, file), 'utf8'), id), source: 'built-in' });
      }
    }
    this.bundledCache = rows;
    return rows;
  }
  custom() {
    const rows = [];
    if (!fs.existsSync(this.folder())) return rows;
    for (const file of fs.readdirSync(this.folder()).sort()) {
      const id = file.replace(/\.md$/, '');
      if (!file.endsWith('.md') || !ID.test(id)) continue;
      try { rows.push({ ...parseAgent(fs.readFileSync(path.join(this.folder(), file), 'utf8'), id), source: 'custom' }); }
      catch (error) { rows.push({ id, name: id, description: `Not usable: ${error.message}`, access: 'read', tools: [], skills: [], steps: 0, body: '', source: 'custom', broken: true }); }
    }
    return rows;
  }
  // Every agent with its on/off state; a custom agent never hides a built-in one (ids are unique).
  list() {
    const off = this.disabled();
    const builtIn = this.bundled();
    const taken = this.reserved();
    return [...builtIn, ...this.custom().filter(a => !taken.has(a.id))].map(a => ({ ...a, enabled: !a.broken && !off.has(a.id) }));
  }
  enabled() { return this.list().filter(a => a.enabled); }
  // By id, old English id or name ("explorer", "Penjelajah" and "penjelajah" all find the same agent).
  get(id) {
    const key = canonical(id);
    const list = this.list();
    const agent = list.find(a => a.id === key) || list.find(a => a.name.toLowerCase() === key);
    check(agent, `No sub-agent "${id}". Available: ${this.enabled().map(a => a.id).join(', ') || 'none'}`);
    check(agent.enabled, `The sub-agent "${agent.id}" is switched off in Settings`);
    return agent;
  }
  read(id) {
    const key = canonical(id);
    const agent = this.list().find(a => a.id === key); check(agent, 'Agent not found');
    const file = agent.source === 'built-in' ? path.join(BUNDLED_AGENTS_DIR, `${key}.md`) : path.join(this.folder(), `${key}.md`);
    return { id: key, source: agent.source, editable: agent.source === 'custom', content: fs.readFileSync(file, 'utf8') };
  }
  // Save a custom agent. Without id a new id is made from its name; built-in agents cannot be overwritten.
  save({ id, content } = {}) {
    const parsed = parseAgent(content);
    const custom = this.custom();
    const builtIn = this.reserved();
    let key = id ? String(id) : '';
    if (key) {
      check(ID.test(key), 'Invalid agent id');
      check(!builtIn.has(key), 'Built-in agents cannot be edited: make a new agent instead (you can copy its text)');
      check(custom.some(a => a.id === key), 'Agent not found');
    } else {
      check(custom.length < MAX_CUSTOM_AGENTS, `Up to ${MAX_CUSTOM_AGENTS} custom agents`);
      const base = parsed.name.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 36) || 'agent';
      const taken = new Set([...builtIn, ...custom.map(a => a.id)]);
      key = base; for (let n = 2; taken.has(key); n++) key = `${base}-${n}`;
    }
    atomic(path.join(this.folder(), `${key}.md`), String(content).replace(/\r\n/g, '\n'));
    return { ...parsed, id: key, source: 'custom', enabled: !this.disabled().has(key) };
  }
  remove(id) {
    check(ID.test(String(id)), 'Invalid agent id');
    check(!this.reserved().has(canonical(id)), 'Built-in agents cannot be removed: switch them off instead');
    const file = path.join(this.folder(), `${id}.md`);
    check(fs.existsSync(file), 'Agent not found');
    fs.rmSync(file);
    this.toggle(id, true);
    return { removed: id };
  }
  // Stored under the current id; an old English id in agents.json is rewritten the first time anything is toggled.
  toggle(id, enabled) {
    check(ID.test(String(id)), 'Invalid agent id');
    const key = canonical(id);
    const off = this.disabled();
    if (enabled) off.delete(key); else off.add(key);
    atomic(this.settingsFile(), JSON.stringify({ disabled: [...off].sort() }, null, 2));
    return { id: key, enabled: !!enabled };
  }
  // Short list for the main agent's system prompt and the delegate tool description.
  index() { return this.enabled().map(a => `${a.id} (${a.access === 'write' ? 'can change the place' : 'read-only'}): ${a.description}`); }
}

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { atomic, check, id, text, safeId } from './store.mjs';

// Skills shipped inside the installer (skills/<name>/SKILL.md + references/*.md). Always available offline;
// each project can switch any of them on or off. They are on unless switched off.
export const BUNDLED_DIR = fileURLToPath(new URL('../skills/', import.meta.url));
let bundledCache = null;
export function bundledSkills() {
  if (bundledCache) return bundledCache;
  const rows = [];
  if (fs.existsSync(BUNDLED_DIR)) {
    for (const name of fs.readdirSync(BUNDLED_DIR).sort()) {
      const file = path.join(BUNDLED_DIR, name, 'SKILL.md');
      if (!/^[a-z0-9][a-z0-9-]{0,80}$/.test(name) || !fs.existsSync(file)) continue;
      const meta = skillMetadata(fs.readFileSync(file, 'utf8'));
      const references = fs.existsSync(path.join(BUNDLED_DIR, name, 'references'))
        ? fs.readdirSync(path.join(BUNDLED_DIR, name, 'references')).filter(f => f.endsWith('.md')).map(f => `references/${f}`) : [];
      rows.push({ id: name, name: meta.name, description: meta.description, source: 'bundled', commit: '', bundled: true, references });
    }
  }
  bundledCache = rows;
  return rows;
}
// First sentence of a description, for the short skill index sent with every AI request.
export function shortDescription(description) {
  const first = String(description).split(/(?<=\.)\s/)[0];
  return first.length > 170 ? first.slice(0, 167) + '…' : first;
}

// Custom skills written by the user (Skills tab) or by the AI (save_skill tool). Stored per project like GitHub skills,
// but with no source repository: only SKILL.md, editable in place.
export const LOCAL_MAX = 60000;
const oneLine = (value, max) => String(value ?? '').replace(/[\r\n]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, max);
export function splitSkill(content) {
  const front = String(content).match(/^---\r?\n[\s\S]*?\r?\n---\r?\n?/);
  return front ? { meta: skillMetadata(content), body: content.slice(front[0].length).replace(/^\s+/, '') } : { meta: null, body: String(content) };
}
export function composeSkill(name, description, body) {
  const yaml = value => JSON.stringify(value); // JSON strings are valid YAML scalars and keep ':' / '#' safe
  return `---\nname: ${yaml(name)}\ndescription: ${yaml(description)}\n---\n\n${body.trim()}\n`;
}
function slug(value) {
  return String(value).toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 60) || 'skill';
}

const headers = { 'User-Agent': 'ProNesiaCLI/0.1', Accept: 'application/vnd.github+json' };
async function fetchLimited(url, json = false) {
  const response = await fetch(url, { headers, signal: AbortSignal.timeout(20000), redirect: 'error' });
  check(response.ok, `GitHub returned ${response.status}; check URL/ref or rate limit`);
  check(Number(response.headers.get('content-length') || 0) <= 300000, 'Skill file exceeds 300 KB');
  const reader = response.body.getReader(); let size = 0; const parts = [];
  for (;;) {
    const { done, value } = await reader.read(); if (done) break;
    size += value.length;
    if (size > 300000) { await reader.cancel(); throw new Error('Skill download exceeds 300 KB'); }
    parts.push(Buffer.from(value));
  }
  const content = Buffer.concat(parts).toString('utf8');
  return json ? JSON.parse(content) : content;
}
export function parseSource(source) {
  const url = new URL(text(source, 2000));
  check(url.protocol === 'https:' && url.hostname === 'github.com' && !url.username && !url.password && !url.port, 'Use an https://github.com URL');
  const parts = url.pathname.replace(/\/$/, '').split('/').slice(1).map(decodeURIComponent);
  const [owner, repo, kind, ref, ...rest] = parts;
  check(typeof owner === 'string' && typeof repo === 'string' && /^[\w-]+$/.test(owner) && /^[\w.-]+$/.test(repo), 'Invalid GitHub repository');
  check(!kind || kind === 'tree' || kind === 'blob', 'Use repository, tree, or SKILL.md URL');
  if (kind) check(ref, 'Missing branch or commit');
  if (kind === 'blob') check(rest.pop() === 'SKILL.md', 'Blob URL must point to SKILL.md');
  check(rest.every(p => p && p !== '.' && p !== '..' && !p.includes('\\') && !p.includes('/')), 'Invalid skill folder');
  return { owner, repo: repo.replace(/\.git$/, ''), ref: ref || 'HEAD', folder: rest.join('/') };
}
export function skillMetadata(content) {
  check(content.length > 0 && !content.includes('\0'), 'Invalid SKILL.md');
  const field = name => {
    const front = content.match(/^---\r?\n([\s\S]*?)\r?\n---/);
    const found = front?.[1].match(new RegExp(`^${name}:\\s*(.+)$`, 'm'));
    if (!found) return undefined;
    const value = found[1].trim();
    if (/^[>|][-+]?$/.test(value)) {
      const following = front[1].slice(found.index + found[0].length).split(/\r?\n/).slice(1);
      const lines = [];
      for (const line of following) { if (line && !/^\s/.test(line)) break; lines.push(line.trim()); }
      return lines.join(value.startsWith('>') ? ' ' : '\n').trim();
    }
    return value.replace(/^['"]|['"]$/g, '');
  };
  return { name: (field('name') || 'Imported skill').slice(0, 120), description: (field('description') || content.split('\n').find(l => l.startsWith('# '))?.slice(2) || 'Read SKILL.md for instructions').slice(0, 400) };
}
export class Skills {
  constructor(store) { this.store = store; this.previews = new Map(); }
  folder(project, key) { return path.join(this.store.project(project), 'skills', safeId(key)); }
  list(project) {
    const state = this.store.state(project);
    const switches = state.bundledSkills || {};
    const bundled = bundledSkills().map(skill => ({ ...skill, enabled: switches[skill.id] !== false }));
    return [...bundled, ...state.skills];
  }
  // Full SKILL.md regardless of on/off (for the panel's Read button).
  bundledFile(key, relative) {
    check(/^references\/[\w.-]+\.md$/.test(relative), 'Invalid reference path');
    return fs.readFileSync(path.join(BUNDLED_DIR, safeId(key), relative), 'utf8');
  }
  content(project, key) {
    const skill = this.list(project).find(s => s.id === key); check(skill, 'Skill not found');
    return fs.readFileSync(skill.bundled ? path.join(BUNDLED_DIR, key, 'SKILL.md') : path.join(this.folder(project, key), 'SKILL.md'), 'utf8');
  }
  read(project, key) {
    const skill = this.list(project).find(s => s.id === key && s.enabled);
    check(skill, 'Skill missing or disabled');
    const body = this.content(project, key);
    return skill.bundled && skill.references.length ? `${body}\n\n(Reference files for read_skill_file: ${skill.references.join(', ')})` : body;
  }
  async readResource(project, key, relativePath) {
    const skill = this.list(project).find(s => s.id === key && s.enabled);
    check(skill, 'Skill missing or disabled');
    text(relativePath, 500);
    const segments = relativePath.split('/');
    check(segments.length <= 12 && segments.every(s => s && s !== '.' && s !== '..' && /^[\w. -]+$/.test(s) && !s.endsWith('.') && !s.endsWith(' ') && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(s)), 'Use a relative skill file path without traversal');
    if (relativePath === 'SKILL.md') return this.read(project, key);
    check(!skill.local, 'Custom skills only contain SKILL.md');
    if (skill.bundled) {
      check(skill.references.includes(relativePath), `Unknown file. Available: ${skill.references.join(', ') || 'none'}`);
      return fs.readFileSync(path.join(BUNDLED_DIR, key, ...segments), 'utf8');
    }
    check(/^[0-9a-f]{40}$/.test(skill.commit), 'Invalid pinned skill commit');
    const target = path.join(this.folder(project, key), 'resources', skill.commit, ...segments);
    if (fs.existsSync(target)) return fs.readFileSync(target, 'utf8');
    const source = parseSource(skill.source);
    const prefix = source.folder ? source.folder.split('/').map(encodeURIComponent).join('/') + '/' : '';
    const content = await fetchLimited(`https://raw.githubusercontent.com/${source.owner}/${source.repo}/${skill.commit}/${prefix}${segments.map(encodeURIComponent).join('/')}`);
    check(!content.includes('\0') && !content.includes('\uFFFD'), 'Only UTF-8 text resources are supported');
    atomic(target, content);
    return content;
  }
  async preview(project, source, existingId) {
    const parsed = parseSource(source);
    if (existingId) check(this.list(project).some(s => s.id === existingId && s.source === source), 'Update source does not match installed skill');
    const base = `https://api.github.com/repos/${parsed.owner}/${parsed.repo}`;
    const commit = await fetchLimited(`${base}/commits/${encodeURIComponent(parsed.ref)}`, true);
    check(/^[0-9a-f]{40}$/.test(commit.sha), 'Invalid commit');
    const raw = `https://raw.githubusercontent.com/${parsed.owner}/${parsed.repo}/${commit.sha}/${parsed.folder ? parsed.folder + '/' : ''}SKILL.md`;
    const content = await fetchLimited(raw);
    const preview = { id: id(), project, source, existingId, commit: commit.sha, content,
      ...skillMetadata(content), expires: Date.now() + 600000 };
    for (const [key, entry] of this.previews) if (entry.expires < Date.now()) this.previews.delete(key);
    this.previews.set(preview.id, preview);
    return preview;
  }
  // Create or update a custom skill. `instructions` may be a whole SKILL.md (front matter is read for name/description).
  save(project, input = {}) {
    let instructions = text(String(input.instructions ?? ''), LOCAL_MAX);
    const parsed = splitSkill(instructions);
    let name = oneLine(input.name, 120), description = oneLine(input.description, 400);
    if (parsed.meta) {
      if (!name && parsed.meta.name !== 'Imported skill') name = oneLine(parsed.meta.name, 120);
      if (!description) description = oneLine(parsed.meta.description, 400);
      instructions = parsed.body;
    }
    check(name, 'Skill name required');
    check(description, 'Describe when the AI should use this skill (one sentence)');
    check(instructions.trim().length >= 10, 'Write the skill instructions (at least a few lines)');
    check(!instructions.includes('\0'), 'Invalid characters in instructions');
    const author = input.author === 'ai' ? 'ai' : 'user';
    const existing = input.id ? this.store.state(project).skills.find(s => s.id === input.id) : null;
    if (input.id) {
      check(!bundledSkills().some(b => b.id === input.id), 'Built-in skills cannot be edited — create a new custom skill instead');
      check(existing, 'Skill not found');
      check(existing.local, 'Only custom skills can be edited here (GitHub skills update from their source)');
    }
    let key = existing?.id;
    if (!key) {
      const taken = new Set(this.list(project).map(s => s.id));
      const base = slug(name); key = base;
      for (let n = 2; taken.has(key); n++) key = `${base}-${n}`;
    }
    safeId(key);
    atomic(path.join(this.folder(project, key), 'SKILL.md'), composeSkill(name, description, instructions));
    const now = new Date().toISOString();
    const entry = { id: key, name, description, source: author === 'ai' ? 'ai' : 'local', commit: '', local: true,
      enabled: existing ? (input.enabled === undefined ? existing.enabled : !!input.enabled) : input.enabled !== false,
      installedAt: existing?.installedAt || now, updatedAt: now, author: existing?.author || author, mode: 'local' };
    this.store.update(project, s => { s.skills = s.skills.filter(x => x.id !== key); s.skills.push(entry); });
    this.store.journal(project, { kind: 'skill', summary: `${existing ? 'Edited' : 'Created'} skill ${name}${author === 'ai' ? ' (AI)' : ''}` });
    return entry;
  }
  // Editable parts of a custom skill for the Skills tab form.
  localSource(project, key) {
    const skill = this.store.state(project).skills.find(s => s.id === key);
    check(skill?.local, 'Only custom skills can be edited');
    const { body } = splitSkill(fs.readFileSync(path.join(this.folder(project, key), 'SKILL.md'), 'utf8'));
    return { id: key, name: skill.name, description: skill.description, instructions: body, enabled: skill.enabled };
  }
  install(project, previewId) {
    const p = this.previews.get(previewId);
    check(p && p.project === project && p.expires > Date.now(), 'Preview expired; preview again');
    const key = p.existingId || id();
    atomic(path.join(this.folder(project, key), 'SKILL.md'), p.content);
    const entry = { id: key, name: p.name, description: p.description, source: p.source, commit: p.commit,
      enabled: false, installedAt: new Date().toISOString(), mode: 'lazy-text-resources' };
    this.store.update(project, s => { s.skills = s.skills.filter(x => x.id !== key); s.skills.push(entry); });
    this.store.journal(project, { kind: 'skill', summary: `${p.existingId ? 'Updated' : 'Installed'} ${p.name}`, commit: p.commit });
    this.previews.delete(previewId);
    return entry;
  }
  toggle(project, key, enabled) {
    if (bundledSkills().some(b => b.id === key)) {
      this.store.update(project, s => { s.bundledSkills = { ...(s.bundledSkills || {}), [key]: !!enabled }; });
      return;
    }
    this.store.update(project, s => { const skill = s.skills.find(x => x.id === key); check(skill, 'Skill not found'); skill.enabled = !!enabled; });
  }
  toggleAll(project, enabled) {
    this.store.update(project, s => {
      s.bundledSkills = Object.fromEntries(bundledSkills().map(b => [b.id, !!enabled]));
      for (const skill of s.skills) skill.enabled = !!enabled;
    });
  }
  remove(project, key) {
    check(!bundledSkills().some(b => b.id === key), 'Built-in skills cannot be removed — switch them off instead');
    // The validated path is always inside this project's skill directory.
    const target = this.folder(project, key);
    fs.rmSync(target, { recursive: true, force: true });
    this.store.update(project, s => { s.skills = s.skills.filter(x => x.id !== key); });
    this.store.journal(project, { kind: 'skill', summary: `Removed skill ${key}` });
  }
}

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const id = () => crypto.randomUUID();
export function check(value, message) { if (!value) throw new Error(message); }
export function text(value, max = 100000) {
  check(typeof value === 'string' && value.length <= max, `Expected text (max ${max} characters)`);
  return value;
}
export function safeId(value) {
  check(typeof value === 'string' && /^[a-zA-Z0-9_-]{1,100}$/.test(value), 'Invalid identifier');
  return value;
}
export function atomic(file, data) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = `${file}.${id()}.tmp`;
  fs.writeFileSync(tmp, data, { mode: 0o600 });
  fs.renameSync(tmp, file);
}
export function readJSON(file, fallback) {
  if (!fs.existsSync(file)) return fallback;
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}
export const MAIN_DOC = 'document.md';
export const DOC_MAX = 500000;
const DOC_EXT = /\.(md|markdown|txt)$/i;
export function sanitizeDocName(value) {
  let name = String(value).replace(/[^A-Za-z0-9 _.\-]+/g, '-').replace(/\.{2,}/g, '.').replace(/^[ .\-]+/, '').trim().slice(0, 80);
  if (!DOC_EXT.test(name)) name = (name || 'document').slice(0, 77) + '.md';
  return name;
}
export function defaultExportFolder() {
  const home = process.env.USERPROFILE || process.env.HOME || '.';
  return path.join(home, 'Documents', 'ProNesiaCLI Docs');
}
export function docName(value) {
  check(typeof value === 'string', 'Document name required');
  let name = value.trim(); if (name && !DOC_EXT.test(name)) name += '.md';
  check(/^[A-Za-z0-9][A-Za-z0-9 _.\-]{0,79}$/.test(name) && !name.includes('..') && DOC_EXT.test(name), 'Document name: letters, numbers, space, _ - . (max 80) ending in .md');
  return name;
}
export class Store {
  constructor(root) {
    this.root = path.resolve(root);
    fs.mkdirSync(this.root, { recursive: true });
    this.tokenFile = path.join(this.root, 'connection-token.txt');
    if (!fs.existsSync(this.tokenFile)) atomic(this.tokenFile, crypto.randomBytes(32).toString('hex'));
    this.token = fs.readFileSync(this.tokenFile, 'utf8').trim();
    this.configFile = path.join(this.root, 'settings.json');
  }
  config() { return readJSON(this.configFile, { cliPaths: {}, custom: null }); }
  saveConfig(value) { atomic(this.configFile, JSON.stringify(value, null, 2)); }
  project(project) {
    const dir = path.join(this.root, 'projects', safeId(project));
    fs.mkdirSync(dir, { recursive: true });
    return dir;
  }
  state(project) {
    return readJSON(path.join(this.project(project), 'state.json'), {
      checkpoint: '', flow: { version: 1, nodes: [], edges: [] }, skills: [], runs: [],
    });
  }
  update(project, fn) {
    const state = this.state(project);
    fn(state);
    atomic(path.join(this.project(project), 'state.json'), JSON.stringify(state, null, 2));
    return state;
  }
  document(project) {
    const file = path.join(this.project(project), 'document.md');
    if (!fs.existsSync(file)) atomic(file, '# ProNesiaCLI Project\n\n## Architecture\nDescribe the systems in this project.\n\n## Rules\n- Read relevant scripts before proposing changes.\n- Keep client and server responsibilities separate.\n\n## Decisions\n');
    return fs.readFileSync(file, 'utf8');
  }
  saveDocument(project, content) {
    atomic(path.join(this.project(project), 'document.md'), text(content, DOC_MAX));
    this.journal(project, { kind: 'document', summary: 'Updated document.md' });
  }
  journal(project, event) {
    const entry = { id: id(), at: new Date().toISOString(), ...event };
    fs.appendFileSync(path.join(this.project(project), 'changes.jsonl'), JSON.stringify(entry) + '\n');
    if (entry.kind === 'change' && entry.status === 'applied') {
      // A short, generated section keeps document.md current without sending the entire audit log.
      const start = '<!-- PRONESIA_RECENT_START -->'; const end = '<!-- PRONESIA_RECENT_END -->';
      const recent = this.history(project, 500).filter(e => e.kind === 'change' && e.status === 'applied').slice(0, 12);
      const section = [start, '## Recent applied changes', '', ...recent.map(e => `- ${e.at}: ${String(e.summary).replace(/[\r\n<>]/g, ' ').slice(0, 180)}`), '', 'Full history: `changes.jsonl`. Source backups: `backups/`.', end].join('\n');
      let document = this.document(project);
      const first = document.indexOf(start); const last = document.indexOf(end, first);
      document = first >= 0 && last >= first ? document.slice(0, first) + section + document.slice(last + end.length) : document.trimEnd() + '\n\n' + section + '\n';
      atomic(path.join(this.project(project), 'document.md'), document);
    }
    return entry;
  }
  docsFolder(project) { const dir = path.join(this.project(project), 'docs'); fs.mkdirSync(dir, { recursive: true }); return dir; }
  listDocs(project) {
    const main = path.join(this.project(project), 'document.md'); this.document(project);
    const pinned = new Set(this.state(project).pinnedDocs || [MAIN_DOC]);
    const rows = [{ name: MAIN_DOC, main: true, pinned: pinned.has(MAIN_DOC), size: fs.statSync(main).size, modified: fs.statSync(main).mtime.toISOString() }];
    for (const name of fs.readdirSync(this.docsFolder(project)).filter(n => DOC_EXT.test(n)).sort((a, b) => a.localeCompare(b))) {
      const stat = fs.statSync(path.join(this.docsFolder(project), name));
      if (stat.isFile()) rows.push({ name, main: false, pinned: pinned.has(name), size: stat.size, modified: stat.mtime.toISOString() });
    }
    return rows;
  }
  // Pinned documents are always given to the AI (AI tab and the CLIs' instruction files).
  pinDoc(project, name, pinned) {
    name = docName(name); check(this.listDocs(project).some(d => d.name === name), 'Document not found');
    this.update(project, s => {
      const list = new Set(s.pinnedDocs || [MAIN_DOC]);
      if (pinned) list.add(name); else list.delete(name);
      s.pinnedDocs = [...list]; s.pinnedAt = new Date().toISOString();
    });
    return this.listDocs(project);
  }
  readDoc(project, name) {
    name = docName(name);
    if (name === MAIN_DOC) return this.document(project);
    const file = path.join(this.docsFolder(project), name); check(fs.existsSync(file), 'Document not found');
    return fs.readFileSync(file, 'utf8');
  }
  saveDoc(project, name, content) {
    name = docName(name); text(content, DOC_MAX);
    if (name === MAIN_DOC) { this.saveDocument(project, content); return name; }
    this.clearTombstone(project, 'docs', name);
    const exists = fs.existsSync(path.join(this.docsFolder(project), name));
    check(exists || this.listDocs(project).length < 200, 'Too many documents (max 200)');
    atomic(path.join(this.docsFolder(project), name), content);
    this.journal(project, { kind: 'document', summary: `${exists ? 'Updated' : 'Created'} docs/${name}` });
    return name;
  }
  docPath(project, name) {
    name = docName(name);
    const file = name === MAIN_DOC ? path.join(this.project(project), MAIN_DOC) : path.join(this.docsFolder(project), name);
    check(fs.existsSync(file), 'Document not found'); return file;
  }
  deleteDoc(project, name) {
    name = docName(name); check(name !== MAIN_DOC, 'The main document cannot be deleted');
    const file = path.join(this.docsFolder(project), name); check(fs.existsSync(file), 'Document not found');
    // Deleted documents are kept as a backup instead of being destroyed.
    const target = path.join(this.project(project), 'backups', 'deleted-docs', `${Date.now()}-${name}`);
    fs.mkdirSync(path.dirname(target), { recursive: true }); fs.renameSync(file, target);
    this.journal(project, { kind: 'document', summary: `Deleted docs/${name} (backup kept)` });
    this.tombstone(project, 'docs', name);
  }
  // Deleted names (with time) so syncing with the copy kept inside the map does not bring them back.
  tombstone(project, kind, name) {
    this.update(project, s => { s.tombstones ||= { docs: {}, boards: {} }; s.tombstones[kind][name] = new Date().toISOString(); });
  }
  clearTombstone(project, kind, name) {
    if (!this.state(project).tombstones?.[kind]?.[name]) return;
    this.update(project, s => { delete s.tombstones[kind][name]; });
  }
  renameDoc(project, from, to) {
    from = docName(from); to = docName(sanitizeDocName(text(to, 300))); check(from !== MAIN_DOC && to !== MAIN_DOC, 'The main document cannot be renamed');
    const dir = this.docsFolder(project); check(fs.existsSync(path.join(dir, from)), 'Document not found');
    check(!fs.existsSync(path.join(dir, to)), 'A document with that name already exists');
    fs.renameSync(path.join(dir, from), path.join(dir, to));
    this.tombstone(project, 'docs', from); this.clearTombstone(project, 'docs', to);
    this.update(project, s => { if (Array.isArray(s.pinnedDocs)) s.pinnedDocs = s.pinnedDocs.map(n => n === from ? to : n); });
    return to;
  }
  uniqueDocName(project, wanted) {
    let name = docName(wanted); const taken = new Set(this.listDocs(project).map(d => d.name.toLowerCase()));
    const ext = path.extname(name); const base = name.slice(0, -ext.length);
    for (let n = 2; taken.has(name.toLowerCase()); n++) name = docName(`${base.slice(0, 70)}-${n}${ext}`);
    return name;
  }
  importDocFiles(project, sources) {
    check(Array.isArray(sources) && sources.length > 0 && sources.length <= 20, 'Give 1-20 file or folder paths');
    const files = [];
    for (const source of sources) {
      text(source, 1000); const resolved = path.resolve(source.trim().replace(/^"|"$/g, ''));
      check(fs.existsSync(resolved), `Not found: ${resolved}`);
      if (fs.statSync(resolved).isDirectory()) {
        for (const name of fs.readdirSync(resolved)) if (DOC_EXT.test(name) && fs.statSync(path.join(resolved, name)).isFile()) files.push(path.join(resolved, name));
      } else { check(DOC_EXT.test(resolved), `Only .md, .markdown or .txt files: ${resolved}`); files.push(resolved); }
    }
    check(files.length > 0, 'No .md/.markdown/.txt files found'); check(files.length <= 50, 'Import at most 50 files at once');
    const imported = [];
    for (const file of files) {
      check(fs.statSync(file).size <= DOC_MAX, `${path.basename(file)} is larger than ${DOC_MAX} bytes`);
      imported.push(this.saveDoc(project, this.uniqueDocName(project, sanitizeDocName(path.basename(file))), fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '')));
    }
    return imported;
  }
  // Writes one document (always the whole file, however many parts the editor shows) to a folder on this PC.
  exportDoc(project, name, folder) {
    const content = this.readDoc(project, name);
    const target = path.resolve(folder ? text(folder, 1000).trim().replace(/^"|"$/g, '') : defaultExportFolder());
    fs.mkdirSync(target, { recursive: true });
    const file = path.join(target, docName(name));
    fs.writeFileSync(file, content, 'utf8');
    return { file, folder: target, bytes: Buffer.byteLength(content) };
  }
  history(project, limit = 100) {
    const file = path.join(this.project(project), 'changes.jsonl');
    if (!fs.existsSync(file)) return [];
    return fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).slice(-limit).map(JSON.parse).reverse();
  }
}

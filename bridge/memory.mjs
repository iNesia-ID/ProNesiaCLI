import fs from 'node:fs';
import path from 'node:path';
import { check, text, atomic, MAIN_DOC } from './store.mjs';
import { validateFlow } from './flow.mjs';
import { normalizePrompts } from './commands.mjs';
// The user's always-on documents (pinned in the Docs tab) plus the list of all documents.
const PINNED_LIMIT = 12000; const PINNED_TOTAL = 30000;
export function projectMemory(app, project) {
  const pinnedNames = new Set(app.store.state(project).pinnedDocs || ['document.md']);
  const docs = app.store.listDocs(project).map(d => ({ name: d.name, pinned: pinnedNames.has(d.name) }));
  const pinned = []; let total = 0;
  for (const doc of docs.filter(d => d.pinned)) {
    let content = '';
    try { content = app.store.readDoc(project, doc.name); } catch { continue; }
    if (doc.name === 'document.md' && /^# ProNesiaCLI Project\s+## Architecture\s+Describe the systems in this project\./.test(content) && content.length < 400) continue; // untouched template
    const room = Math.min(PINNED_LIMIT, PINNED_TOTAL - total); if (room <= 200) break;
    const cut = content.length > room ? content.slice(0, room) + `\n…(truncated — read_doc("${doc.name}") for the rest)` : content;
    pinned.push({ name: doc.name, content: cut }); total += cut.length;
  }
  return { docs, pinned, global: globalRules(app), repo: repoRules(app, project) };
}

// The user's global rules: apply to every place on this PC (global-rules.md in the data folder). A place's own rules win on conflict.
export const RULES_LIMIT = 20000;
export function globalRules(app) {
  try { return fs.readFileSync(path.join(app.store.root, 'global-rules.md'), 'utf8').replace(/^\uFEFF/, '').trim().slice(0, RULES_LIMIT); }
  catch { return ''; }
}
export function saveGlobalRules(app, value) {
  const content = text(String(value ?? ''), RULES_LIMIT).replace(/\r\n/g, '\n').trim();
  const file = path.join(app.store.root, 'global-rules.md');
  if (content) atomic(file, content + '\n'); else fs.rmSync(file, { force: true });
  return content;
}
// The Rojo project folder of this place (this PC only, never synced to the map). Its AGENTS.md (or CLAUDE.md) is given to the AI too.
const REPO_FILES = ['AGENTS.md', 'CLAUDE.md'];
export function rojoFolder(app, project) {
  const folder = app.store.state(project).rojoFolder;
  return typeof folder === 'string' ? folder : '';
}
export function repoRules(app, project) {
  const folder = rojoFolder(app, project); if (!folder) return null;
  for (const name of REPO_FILES) {
    const file = path.join(folder, name);
    try {
      if (!fs.statSync(file).isFile()) continue;
      const raw = fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
      const content = raw.length > PINNED_LIMIT ? raw.slice(0, PINNED_LIMIT) + `\n…(truncated, ${raw.length} characters in ${name})` : raw;
      return { folder, file: name, size: raw.length, content };
    } catch { /* file not there */ }
  }
  return { folder, file: '', size: 0, content: '' };
}
export function setRojoFolder(app, project, value) {
  let folder = text(String(value ?? ''), 1000).trim().replace(/^"|"$/g, '');
  if (folder) {
    check(path.isAbsolute(folder), 'Rojo folder must be a full path, for example C:\\Users\\me\\my-game');
    folder = path.resolve(folder);
    check(fs.existsSync(folder) && fs.statSync(folder).isDirectory(), `Folder not found: ${folder}`);
    // ProNesiaCLI writes its own AGENTS.md into the place folders it manages: reading that back would loop.
    const root = app.store.root; const inside = path.relative(root, folder);
    check(inside.startsWith('..') || path.isAbsolute(inside), 'Pick the folder of your Rojo project, not a ProNesiaCLI data folder');
  }
  app.store.update(project, s => { if (folder) s.rojoFolder = folder; else delete s.rojoFolder; });
  return folder;
}

// Sync with the copy the plugin keeps in the map (ServerStorage.ProNesiaCLI; ProNesiaProject is the legacy name), so docs and flow boards follow the
// map to another PC or Team Create collaborator. Per item the newer copy wins; deletions are remembered (tombstones).
const newer = (a, b) => String(a || '') > String(b || '');
export function syncMemory(app, project, place = {}) {
  const store = app.store; const changed = [];
  const tomb = store.state(project).tombstones || { docs: {}, boards: {} };
  const localDocs = new Map(store.listDocs(project).map(d => [d.name, d]));
  for (const doc of Array.isArray(place.docs) ? place.docs.slice(0, 200) : []) {
    const name = String(doc.name || ''); const modified = String(doc.modified || '');
    if (!name || typeof doc.content !== 'string' || (tomb.docs?.[name] && !newer(modified, tomb.docs[name]))) continue;
    const local = localDocs.get(name);
    if (local && !newer(modified, local.modified)) continue;
    try {
      if (local && store.readDoc(project, name) === doc.content) continue;
      store.saveDoc(project, name, text(doc.content, 500000));
      const when = new Date(modified); if (!Number.isNaN(when.getTime())) fs.utimesSync(store.docPath(project, name), when, when);
      changed.push(name);
    } catch { /* invalid name or too large: keep the local copy */ }
  }
  if (Array.isArray(place.pinned) && place.pinnedAt && newer(place.pinnedAt, store.state(project).pinnedAt)) {
    store.update(project, s => { s.pinnedDocs = place.pinned.filter(n => typeof n === 'string').slice(0, 50); s.pinnedAt = place.pinnedAt; });
  }
  // Project quick prompts (/commands of this place): the newer copy wins, like the pinned list.
  if (typeof place.prompts === 'string' && place.promptsAt && newer(place.promptsAt, store.state(project).promptsAt)) {
    try {
      const list = normalizePrompts(JSON.parse(place.prompts));
      store.update(project, s => { s.prompts = list; s.promptsAt = String(place.promptsAt); });
      changed.push('prompts');
    } catch { /* invalid JSON in the map: keep the local copy */ }
  }
  const boardRows = Array.isArray(place.boards) ? place.boards.slice(0, 40) : [];
  if (boardRows.length) {
    store.update(project, state => {
      state.boards ||= [];
      for (const row of boardRows) {
        const name = String(row.name || '').slice(0, 60); const updatedAt = String(row.updatedAt || '');
        if (!name || (state.tombstones?.boards?.[name] && !newer(updatedAt, state.tombstones.boards[name]))) continue;
        let flow; try { flow = validateFlow(typeof row.flowJson === 'string' ? JSON.parse(row.flowJson) : row.flow); } catch { continue; }
        const local = state.boards.find(b => b.name.toLowerCase() === name.toLowerCase());
        if (local && !newer(updatedAt, local.updatedAt)) continue;
        if (local) { local.flow = flow; local.rev += 1; local.by = 'sync'; local.updatedAt = updatedAt; }
        else {
          let key = name.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '').slice(0, 32) || 'board';
          for (let n = 2; state.boards.some(b => b.id === key); n++) key = `${key}_${n}`;
          state.boards.push({ id: key, name, rev: 1, by: 'sync', updatedAt, flow });
        }
        changed.push(`flow:${name}`);
      }
    });
  }
  if (changed.length) app.wake(true);
  return { changed, ...exportMemory(app, project) };
}
export function exportMemory(app, project) {
  const store = app.store; const state = store.state(project);
  const docs = store.listDocs(project).map(d => ({ name: d.name, modified: d.modified, content: store.readDoc(project, d.name) }))
    .filter(d => !(d.name === MAIN_DOC && /^# ProNesiaCLI Project\s+## Architecture\s+Describe the systems/.test(d.content) && d.content.length < 400));
  const boards = (state.boards || []).filter(b => b.flow?.nodes?.length).map(b => ({ name: b.name, updatedAt: b.updatedAt, flowJson: JSON.stringify(b.flow) }));
  const tomb = state.tombstones || { docs: {}, boards: {} };
  // Only items deleted here are removed from the map's copy; anything else the map has is kept.
  return { docs, boards, pinned: state.pinnedDocs || [MAIN_DOC], pinnedAt: state.pinnedAt || '',
    prompts: state.promptsAt ? JSON.stringify(state.prompts || []) : '', promptsAt: state.promptsAt || '',
    deleted: { docs: Object.keys(tomb.docs || {}), boards: Object.keys(tomb.boards || {}) } };
}

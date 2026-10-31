import { check, text } from './store.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { validateFlow, emptyFlow, applyDraw, templateFlow, fromMermaid } from './flow.mjs';

const MAX_BOARDS = 40;

function legacy(flow) {
  try { return flow?.nodes?.length ? validateFlow(flow) : emptyFlow(); } catch { return emptyFlow(); }
}
// Older projects kept one diagram in state.flow; it becomes the "Main" board.
function ensure(state) {
  if (!Array.isArray(state.boards) || !state.boards.length) {
    state.boards = [{ id: 'main', name: 'Main', rev: 1, by: 'panel', updatedAt: new Date().toISOString(), flow: legacy(state.flow) }];
  }
  delete state.flow;
  return state.boards;
}
const meta = b => ({ id: b.id, name: b.name, rev: b.rev, by: b.by, updatedAt: b.updatedAt, nodes: b.flow.nodes.length, links: b.flow.edges.length });
function find(boards, ref) {
  if (!ref) return null;
  const key = String(ref).trim().toLowerCase();
  return boards.find(b => b.id === ref) || boards.find(b => b.name.toLowerCase() === key) || null;
}
function slug(name) { return (name.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '').slice(0, 32) || 'board'); }
function cleanName(name) {
  const value = text(name ?? '', 200).replace(/[\r\n\t]+/g, ' ').trim().slice(0, 60);
  check(value, 'Board name required');
  return value;
}
function uniqueId(boards, name) {
  const base = slug(name); let key = base;
  for (let n = 2; boards.some(b => b.id === key); n++) key = `${base}_${n}`;
  return key;
}

export function listBoards(store, project) {
  const state = store.state(project);
  if (!Array.isArray(state.boards) || !state.boards.length || state.flow) store.update(project, ensure);
  return ensure(store.state(project)).map(meta);
}
export function getBoard(store, project, ref) {
  const boards = ensure(store.state(project));
  const board = ref ? find(boards, ref) : boards[0];
  check(board, `Flow board "${ref}" not found`);
  return board;
}
export function saveBoard(store, project, ref, flow, by = 'panel') {
  const clean = validateFlow(flow); let saved;
  store.update(project, state => {
    const boards = ensure(state); const board = ref ? find(boards, ref) : boards[0];
    check(board, `Flow board "${ref}" not found`);
    board.flow = clean; board.rev += 1; board.by = by; board.updatedAt = new Date().toISOString(); saved = board;
  });
  return saved;
}
export function createBoard(store, project, name, template = 'blank', by = 'panel') {
  const flow = templateFlow(template); let created;
  store.update(project, state => {
    const boards = ensure(state);
    check(boards.length < MAX_BOARDS, `Maximum ${MAX_BOARDS} boards`);
    let clean = cleanName(name); const base = clean;
    for (let n = 2; find(boards, clean); n++) clean = `${base} ${n}`;
    created = { id: uniqueId(boards, clean), name: clean, rev: 1, by, updatedAt: new Date().toISOString(), flow };
    boards.push(created);
  });
  return created;
}
export function renameBoard(store, project, ref, name) {
  let renamed;
  store.update(project, state => {
    const boards = ensure(state); const board = find(boards, ref); check(board, 'Board not found');
    const clean = cleanName(name); const other = find(boards, clean);
    check(!other || other === board, 'Another board already has that name');
    state.tombstones ||= { docs: {}, boards: {} }; state.tombstones.boards[board.name] = new Date().toISOString();
    board.name = clean; board.rev += 1; board.updatedAt = new Date().toISOString(); renamed = board;
  });
  return renamed;
}
export function deleteBoard(store, project, ref) {
  store.update(project, state => {
    const boards = ensure(state); const board = find(boards, ref); check(board, 'Board not found');
    check(boards.length > 1, 'Keep at least one board');
    state.boards = boards.filter(b => b !== board);
    state.tombstones ||= { docs: {}, boards: {} }; state.tombstones.boards[board.name] = new Date().toISOString();
  });
  return listBoards(store, project);
}
// The AI tool: draws on a board (created when it does not exist yet).
export function drawOnBoard(store, project, args = {}) {
  const name = args.board ? cleanName(args.board) : null;
  let result;
  store.update(project, state => {
    const boards = ensure(state);
    let board = name ? find(boards, name) : boards[0];
    if (!board) {
      check(boards.length < MAX_BOARDS, `Maximum ${MAX_BOARDS} boards`);
      board = { id: uniqueId(boards, name), name, rev: 0, by: 'ai', updatedAt: '', flow: emptyFlow() };
      boards.push(board);
    }
    board.flow = applyDraw(board.flow, args);
    board.rev += 1; board.by = 'ai'; board.updatedAt = new Date().toISOString();
    result = board;
  });
  return result;
}
export function compactBoard(board) {
  return {
    board: board.name, direction: board.flow.direction,
    nodes: board.flow.nodes.map(n => ({ id: n.id, label: n.label, kind: n.kind, ...(n.lane ? { lane: n.lane } : {}),
      ...(n.detail ? { detail: n.detail.slice(0, 300) } : {}), ...(n.rows.length ? { rows: n.rows } : {}), ...(n.path ? { path: n.path } : {}) })),
    edges: board.flow.edges.map(e => ({ id: e.id, from: e.from, to: e.to, ...(e.label ? { label: e.label } : {}), ...(e.style !== 'solid' ? { style: e.style } : {}) })),
  };
}
export function boardsSummary(store, project) {
  return ensure(store.state(project)).map(b => `${b.name} (${b.flow.nodes.length} nodes)`).join(', ');
}

// Export / import
export function defaultFlowFolder() {
  const home = process.env.USERPROFILE || process.env.HOME || '.';
  return path.join(home, 'Documents', 'ProNesiaCLI Flows');
}
const fileSafe = name => String(name).replace(/[<>:"/\\|?*\x00-\x1f]+/g, '-').replace(/\s+/g, ' ').trim().slice(0, 80) || 'board';
// One board -> "<name>.flow.json"; all boards -> one "<label>.flows.json" bundle. Both import back with positions.
export function exportBoards(store, project, { board, all, folder, label }) {
  const target = path.resolve(folder ? text(folder, 1000).trim().replace(/^"|"$/g, '') : defaultFlowFolder());
  fs.mkdirSync(target, { recursive: true });
  const boards = ensure(store.state(project));
  if (all) {
    const file = path.join(target, `${fileSafe(label || 'Flow boards')}.flows.json`);
    fs.writeFileSync(file, JSON.stringify({ pronesiaFlows: 1, boards: boards.map(b => ({ name: b.name, flow: b.flow })) }, null, 2));
    return { file, count: boards.length };
  }
  const b = (board ? find(boards, board) : boards[0]); check(b, 'Board not found');
  const file = path.join(target, `${fileSafe(b.name)}.flow.json`);
  fs.writeFileSync(file, JSON.stringify({ pronesiaFlow: 1, name: b.name, flow: b.flow }, null, 2));
  return { file, count: 1 };
}
// Accepts .flow.json (one board), .flows.json (many), plain flow JSON, and Mermaid (.mmd/.md/.txt).
function parseFlowFile(name, content) {
  const base = String(name).replace(/\.(flows?\.json|json|mmd|mermaid|md|txt)$/i, '');
  const trimmed = content.replace(/^\uFEFF/, '').trim();
  if (trimmed.startsWith('{')) {
    const data = JSON.parse(trimmed);
    // Bundles skip empty boards (every map has an empty "Main" by default).
    if (Array.isArray(data.boards)) return data.boards.filter(b => b.flow?.nodes?.length).map(b => ({ name: b.name || base, flow: validateFlow(b.flow) }));
    if (data.flow) return [{ name: data.name || base, flow: validateFlow(data.flow) }];
    return [{ name: base, flow: validateFlow(data) }];
  }
  const mermaid = trimmed.match(/```mermaid\s*([\s\S]*?)```/);
  return [{ name: base, flow: fromMermaid(mermaid ? mermaid[1] : trimmed) }];
}
export function importBoardFiles(store, project, files) {
  check(Array.isArray(files) && files.length > 0 && files.length <= 50, 'Give 1-50 files');
  const imported = []; const failed = [];
  for (const file of files) {
    try {
      text(file.content, 5000000);
      for (const item of parseFlowFile(file.name, file.content)) {
        const created = createBoard(store, project, item.name || 'Imported');
        saveBoard(store, project, created.id, item.flow, 'panel');
        imported.push(created.name);
      }
    } catch (error) { failed.push(`${file.name}: ${error.message}`); }
  }
  check(imported.length > 0, failed.join('; ') || 'Nothing imported');
  return { imported, failed, boards: listBoards(store, project) };
}
export function readFlowPaths(paths) {
  check(Array.isArray(paths) && paths.length > 0 && paths.length <= 20, 'Give 1-20 file or folder paths');
  const files = []; const pattern = /\.(flows?\.json|json|mmd|mermaid)$/i;
  for (const raw of paths) {
    const resolved = path.resolve(text(raw, 1000).trim().replace(/^"|"$/g, ''));
    check(fs.existsSync(resolved), `Not found: ${resolved}`);
    const list = fs.statSync(resolved).isDirectory() ? fs.readdirSync(resolved).filter(n => pattern.test(n)).map(n => path.join(resolved, n)) : [resolved];
    for (const file of list) {
      check(fs.statSync(file).size <= 5000000, `${path.basename(file)} is too large`);
      files.push({ name: path.basename(file), content: fs.readFileSync(file, 'utf8') });
    }
  }
  check(files.length > 0, 'No .flow.json, .flows.json, .json or .mmd files found');
  return files;
}

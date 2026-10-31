import { check, text, safeId } from './store.mjs';

export const KINDS = ['start', 'end', 'process', 'decision', 'screen', 'system', 'event', 'data', 'note', 'lane'];
export const COLORS = ['teal', 'blue', 'green', 'red', 'amber', 'purple', 'pink', 'gray'];
export const SIDES = ['auto', 'top', 'right', 'bottom', 'left'];
export const MAX_NODES = 300;
export const MAX_EDGES = 600;
const KIND_ALIAS = {
  action: 'process', step: 'process', task: 'process', io: 'process', input: 'process', output: 'process', activity: 'process',
  terminal: 'start', begin: 'start', entry: 'start', stop: 'end', finish: 'end', exit: 'end',
  condition: 'decision', choice: 'decision', branch: 'decision', check: 'decision',
  ui: 'screen', page: 'screen', menu: 'screen', gui: 'screen',
  service: 'system', module: 'system', server: 'system', manager: 'system',
  signal: 'event', remote: 'event', remoteevent: 'event', trigger: 'event',
  table: 'data', database: 'data', db: 'data', datastore: 'data', stats: 'data',
  comment: 'note', annotation: 'note', group: 'lane', swimlane: 'lane', subgraph: 'lane',
};

export function normalizeKind(kind) {
  const key = String(kind || 'process').toLowerCase().replace(/[^a-z]/g, '');
  const value = KIND_ALIAS[key] || key;
  return KINDS.includes(value) ? value : 'process';
}
export function defaultSize(kind, rows = 0) {
  switch (kind) {
    case 'start': case 'end': return [168, 48];
    case 'decision': return [136, 136];
    case 'event': return [160, 52];
    case 'data': return [260, 40 + Math.max(1, rows) * 24];
    case 'note': return [210, 96];
    case 'lane': return [520, 360];
    case 'screen': return [200, 112];
    case 'system': return [196, 76];
    default: return [184, 64];
  }
}
const num = (value, low, high, fallback) => Number.isFinite(value) ? Math.max(low, Math.min(high, Math.round(value))) : fallback;
const has = value => Number.isFinite(value);
export const emptyFlow = () => ({ version: 2, direction: 'TB', nodes: [], edges: [] });

export function validateFlow(flow) {
  check(flow && typeof flow === 'object' && Array.isArray(flow.nodes), 'Flow must have nodes:[] and edges:[]');
  const edgesIn = Array.isArray(flow.edges) ? flow.edges : [];
  check(flow.nodes.length <= MAX_NODES && edgesIn.length <= MAX_EDGES, `Flow too large (${MAX_NODES} nodes / ${MAX_EDGES} links maximum)`);
  const ids = new Set();
  const nodes = flow.nodes.map(n => {
    check(n && typeof n === 'object', 'Each node must be an object');
    safeId(n.id); check(!ids.has(n.id), `Duplicate node id "${n.id}"`); ids.add(n.id);
    const kind = normalizeKind(n.kind);
    const rows = kind === 'data' && Array.isArray(n.rows)
      ? n.rows.slice(0, 40).map(r => text(Array.isArray(r) ? r.join(' | ') : String(r ?? ''), 300)) : [];
    const [dw, dh] = defaultSize(kind, rows.length);
    let w = num(n.w, 64, 4000, dw); let h = num(n.h, 32, 4000, dh);
    if (kind === 'decision') { w = Math.min(Math.max(w, h), 400); h = w; }
    if (kind === 'data') h = defaultSize('data', rows.length)[1];
    return { id: n.id, label: text(n.label ?? '', 300), kind, x: num(n.x, -20000, 20000, 0), y: num(n.y, -20000, 20000, 0), w, h,
      color: COLORS.includes(n.color) ? n.color : '', detail: text(n.detail ?? '', 4000), path: text(n.path ?? '', 1000),
      lane: typeof n.lane === 'string' ? n.lane : '', rows };
  });
  const lanes = new Set(nodes.filter(n => n.kind === 'lane').map(n => n.id));
  for (const n of nodes) if (n.lane && (n.kind === 'lane' || !lanes.has(n.lane))) n.lane = '';
  const edgeIds = new Set();
  const edges = edgesIn.map((e, index) => {
    check(e && ids.has(e.from) && ids.has(e.to), `Link refers to a missing node (${e?.from} → ${e?.to})`);
    let key = typeof e.id === 'string' && /^[\w-]{1,64}$/.test(e.id) ? e.id : `e${index + 1}`;
    for (let n = 2; edgeIds.has(key); n++) key = `e${index + 1}_${n}`;
    edgeIds.add(key);
    return { id: key, from: e.from, to: e.to, label: text(e.label ?? '', 200),
      style: ['solid', 'dashed', 'dotted'].includes(e.style) ? e.style : 'solid',
      route: ['ortho', 'straight', 'curve'].includes(e.route) ? e.route : 'ortho',
      arrow: ['end', 'both', 'none'].includes(e.arrow) ? e.arrow : 'end',
      fromSide: SIDES.includes(e.fromSide) ? e.fromSide : 'auto', toSide: SIDES.includes(e.toSide) ? e.toSide : 'auto',
      bend: num(e.bend, -4000, 4000, 0) };
  });
  return { version: 2, direction: flow.direction === 'LR' ? 'LR' : 'TB', nodes, edges };
}

// Layered (Sugiyama-style) layout: break cycles, rank by longest path, order layers by barycenter,
// align nodes with their parents, then pack swimlanes side by side.
export function layoutFlow(input, direction) {
  const flow = structuredClone(input);
  flow.direction = (direction || flow.direction) === 'LR' ? 'LR' : 'TB';
  const TB = flow.direction === 'TB';
  const main = n => TB ? n.h : n.w; const cross = n => TB ? n.w : n.h;
  const linked = new Set(flow.edges.flatMap(e => [e.from, e.to]));
  const graph = flow.nodes.filter(n => n.kind !== 'lane' && (n.kind !== 'note' || linked.has(n.id)));
  const byId = new Map(graph.map(n => [n.id, n]));
  const links = flow.edges.filter(e => e.from !== e.to && byId.has(e.from) && byId.has(e.to));
  const outs = new Map(graph.map(n => [n.id, []]));
  for (const e of links) outs.get(e.from).push(e);

  // 1. Cycles: DFS from start nodes / sources first; edges back into the DFS stack are reversed for ranking.
  const indeg = new Map(graph.map(n => [n.id, 0]));
  for (const e of links) indeg.set(e.to, indeg.get(e.to) + 1);
  const roots = [...graph.filter(n => n.kind === 'start'), ...graph.filter(n => n.kind !== 'start' && indeg.get(n.id) === 0), ...graph];
  const seen = new Map(); const back = new Set(); const discovery = [];
  const visit = id => {
    seen.set(id, 1); discovery.push(id);
    for (const e of outs.get(id)) { const s = seen.get(e.to); if (s === 1) back.add(e); else if (!s) visit(e.to); }
    seen.set(id, 2);
  };
  for (const n of roots) if (!seen.has(n.id)) visit(n.id);
  const dag = links.map(e => back.has(e) ? { from: e.to, to: e.from } : { from: e.from, to: e.to });
  const preds = new Map(graph.map(n => [n.id, []])); const succs = new Map(graph.map(n => [n.id, []]));
  for (const e of dag) { preds.get(e.to).push(e.from); succs.get(e.from).push(e.to); }

  // 2. Ranks (longest path).
  const rank = new Map(); const remaining = new Map(graph.map(n => [n.id, preds.get(n.id).length]));
  const queue = graph.filter(n => remaining.get(n.id) === 0).map(n => n.id);
  for (const id of queue) rank.set(id, 0);
  while (queue.length) {
    const id = queue.shift();
    for (const next of succs.get(id)) {
      rank.set(next, Math.max(rank.get(next) ?? 0, rank.get(id) + 1));
      remaining.set(next, remaining.get(next) - 1);
      if (remaining.get(next) === 0) queue.push(next);
    }
  }
  for (const n of graph) if (!rank.has(n.id)) rank.set(n.id, 0);
  // End nodes sit on the last layer of their branch, never above their parents.
  const layerCount = graph.length ? Math.max(...rank.values()) + 1 : 0;

  // 3. Order inside layers: discovery order, then barycenter sweeps; lanes keep their band order.
  const laneOrder = ['', ...flow.nodes.filter(n => n.kind === 'lane').map(n => n.id)];
  const band = n => Math.max(0, laneOrder.indexOf(n.lane || ''));
  const layers = Array.from({ length: layerCount }, () => []);
  for (const id of discovery) layers[rank.get(id)].push(byId.get(id));
  const position = new Map();
  const index = () => layers.forEach(layer => layer.forEach((n, i) => position.set(n.id, i)));
  const sortLayer = (layer, neighbours) => {
    const key = new Map(layer.map((n, i) => {
      const list = neighbours.get(n.id).filter(id => position.has(id));
      return [n.id, list.length ? list.reduce((s, id) => s + position.get(id), 0) / list.length : i];
    }));
    layer.sort((a, b) => band(a) - band(b) || key.get(a.id) - key.get(b.id));
  };
  index();
  for (let pass = 0; pass < 6; pass++) {
    for (let r = 1; r < layerCount; r++) { sortLayer(layers[r], preds); index(); }
    for (let r = layerCount - 2; r >= 0; r--) { sortLayer(layers[r], succs); index(); }
  }
  for (const layer of layers) layer.sort((a, b) => band(a) - band(b) || position.get(a.id) - position.get(b.id));

  // 4. Coordinates. Main axis = layer direction (y for TB), cross axis = along a layer.
  const GAP_MAIN = 72; const GAP_CROSS = 52; const LANE_PAD = 32; const LANE_HEAD = 64; const LANE_GAP = 28;
  const lanesUsed = laneOrder.length > 1 && graph.some(n => n.lane);
  const mainStart = []; let cursor = lanesUsed && TB ? LANE_HEAD : 0;
  for (let r = 0; r < layerCount; r++) {
    mainStart.push(cursor);
    cursor += Math.max(...layers[r].map(main)) + GAP_MAIN;
  }
  const totalMain = Math.max(0, cursor - GAP_MAIN);
  const crossPos = new Map(); // relative to band
  const bands = new Map();
  for (const n of graph) { const b = band(n); if (!bands.has(b)) bands.set(b, []); bands.get(b).push(n); }
  for (let r = 0; r < layerCount; r++) {
    const groups = new Map();
    for (const n of layers[r]) { const b = band(n); if (!groups.has(b)) groups.set(b, []); groups.get(b).push(n); }
    for (const [b, group] of groups) {
      const sizes = group.map(cross); const total = sizes.reduce((s, v) => s + v, 0) + GAP_CROSS * (group.length - 1);
      let packed = -total / 2; const desired = []; const actual = [];
      group.forEach((n, i) => {
        const parents = preds.get(n.id).filter(id => crossPos.has(id) && band(byId.get(id)) === b);
        const want = parents.length ? parents.reduce((s, id) => s + crossPos.get(id) + cross(byId.get(id)) / 2, 0) / parents.length - sizes[i] / 2 : null;
        const min = i === 0 ? -Infinity : actual[i - 1] + sizes[i - 1] + GAP_CROSS;
        const pos = Math.max(min, want ?? packed);
        desired.push(want); actual.push(pos); packed = pos + sizes[i] + GAP_CROSS;
      });
      const deltas = desired.map((w, i) => w === null ? null : w - actual[i]).filter(v => v !== null);
      const shift = deltas.length ? deltas.reduce((s, v) => s + v, 0) / deltas.length : 0;
      group.forEach((n, i) => crossPos.set(n.id, actual[i] + shift));
    }
  }
  // Pack bands (swimlanes) next to each other along the cross axis.
  let offset = 0; const laneBox = new Map();
  const bandKeys = [...new Set([...bands.keys(), ...(lanesUsed ? laneOrder.map((_, i) => i).slice(1) : [])])].sort((a, b) => a - b);
  for (const b of bandKeys) {
    const members = bands.get(b) || [];
    const lo = members.length ? Math.min(...members.map(n => crossPos.get(n.id))) : 0;
    const hi = members.length ? Math.max(...members.map(n => crossPos.get(n.id) + cross(n))) : 240;
    const framed = lanesUsed && b > 0;
    const padStart = framed ? (TB ? LANE_PAD : LANE_HEAD) : 0; const padEnd = framed ? LANE_PAD : 0;
    for (const n of members) crossPos.set(n.id, crossPos.get(n.id) - lo + offset + padStart);
    if (framed) laneBox.set(laneOrder[b], { start: offset, size: hi - lo + padStart + padEnd });
    if (members.length || framed) offset += hi - lo + padStart + padEnd + (framed ? LANE_GAP : GAP_CROSS);
  }
  for (const n of graph) {
    const m = mainStart[rank.get(n.id)] + (Math.max(...layers[rank.get(n.id)].map(main)) - main(n)) / 2;
    const c = crossPos.get(n.id);
    if (TB) { n.x = c; n.y = m; } else { n.x = m; n.y = c; }
  }
  for (const lane of flow.nodes.filter(n => n.kind === 'lane')) {
    const box = laneBox.get(lane.id);
    if (!box) continue;
    if (TB) { lane.x = box.start; lane.y = 0; lane.w = box.size; lane.h = totalMain + LANE_PAD; }
    else { lane.x = -LANE_PAD; lane.y = box.start; lane.w = totalMain + LANE_PAD * 2; lane.h = box.size; }
  }
  // Empty lanes and loose notes go after everything else.
  const placed = flow.nodes.filter(n => byId.has(n.id) || laneBox.has(n.id));
  let maxX = placed.length ? Math.max(...placed.map(n => n.x + n.w)) : 0;
  let minY = placed.length ? Math.min(...placed.map(n => n.y)) : 0;
  let stack = minY;
  for (const n of flow.nodes) {
    if (byId.has(n.id) || laneBox.has(n.id)) continue;
    n.x = maxX + 64; n.y = stack; stack += n.h + 24;
  }
  // Shift to positive coordinates with a margin.
  if (flow.nodes.length) {
    const dx = 40 - Math.min(...flow.nodes.map(n => n.x)); const dy = 40 - Math.min(...flow.nodes.map(n => n.y));
    for (const n of flow.nodes) { n.x = Math.round(n.x + dx); n.y = Math.round(n.y + dy); }
  }
  for (const e of flow.edges) { e.fromSide = 'auto'; e.toSide = 'auto'; e.bend = 0; }
  return flow;
}

// Places only the new nodes (keeps the user's arrangement): each one keeps its layout offset from a neighbour that
// already has a position, then is nudged sideways until it overlaps nothing.
export function placeNew(flow, freshIds) {
  const laid = layoutFlow(flow); const target = new Map(laid.nodes.map(n => [n.id, n]));
  const placed = flow.nodes.filter(n => !freshIds.has(n.id));
  const TB = flow.direction !== 'LR';
  const overlaps = n => placed.some(o => o.kind !== 'lane' && n.kind !== 'lane' && n.x < o.x + o.w + 24 && o.x < n.x + n.w + 24 && n.y < o.y + o.h + 24 && o.y < n.y + n.h + 24);
  const bottom = placed.length ? Math.max(...placed.map(n => n.y + n.h)) : 0;
  const left = placed.length ? Math.min(...placed.map(n => n.x)) : 40;
  let anchor = null;
  for (const n of flow.nodes) {
    if (!freshIds.has(n.id)) continue;
    const neighbour = flow.edges.map(e => e.from === n.id ? e.to : e.to === n.id ? e.from : null)
      .map(id => id && placed.find(p => p.id === id)).find(Boolean);
    const t = target.get(n.id);
    if (neighbour) { const tn = target.get(neighbour.id); n.x = neighbour.x + (t.x - tn.x); n.y = neighbour.y + (t.y - tn.y); }
    else {
      if (!anchor) anchor = { x: left - t.x, y: bottom + 96 - t.y };
      n.x = t.x + anchor.x; n.y = t.y + anchor.y;
      if (n.kind === 'lane') { n.w = t.w; n.h = t.h; }
    }
    for (let guard = 0; guard < 60 && overlaps(n); guard++) { if (TB) n.x += n.w / 2 + 24; else n.y += n.h / 2 + 24; }
    n.x = Math.round(n.x); n.y = Math.round(n.y);
    placed.push(n);
  }
  return flow;
}

// Edits a flow the way the AI tool describes it: replace (new diagram) or merge (update/add by id, remove ids).
export function applyDraw(current, args = {}) {
  const replace = args.mode !== 'merge';
  const base = replace ? { ...emptyFlow(), direction: current?.direction || 'TB' } : structuredClone(current || emptyFlow());
  let incoming = { nodes: Array.isArray(args.nodes) ? args.nodes : [], edges: Array.isArray(args.edges) ? args.edges : [] };
  if (typeof args.mermaid === 'string' && args.mermaid.trim()) {
    const parsed = parseMermaid(args.mermaid);
    incoming = { nodes: [...parsed.nodes, ...incoming.nodes], edges: [...parsed.edges, ...incoming.edges] };
    if (!args.direction) base.direction = parsed.direction;
  }
  if (args.direction) base.direction = args.direction === 'LR' ? 'LR' : 'TB';
  const remove = new Set(Array.isArray(args.remove) ? args.remove.map(String) : []);
  base.nodes = base.nodes.filter(n => !remove.has(n.id));
  base.edges = base.edges.filter(e => !remove.has(e.id) && !remove.has(e.from) && !remove.has(e.to) && !remove.has(`${e.from}->${e.to}`));
  const existing = new Map(base.nodes.map(n => [n.id, n]));
  const fresh = new Set();
  for (const raw of incoming.nodes) {
    check(raw && typeof raw.id === 'string', 'Each node needs an id');
    const old = existing.get(raw.id);
    if (old) {
      if (raw.kind !== undefined && normalizeKind(raw.kind) !== old.kind) { delete old.w; delete old.h; }
      for (const key of ['label', 'kind', 'detail', 'path', 'lane', 'rows', 'color', 'x', 'y', 'w', 'h']) if (raw[key] !== undefined) old[key] = raw[key];
    } else {
      const node = { ...raw }; base.nodes.push(node); existing.set(node.id, node);
      if (!has(raw.x) || !has(raw.y)) fresh.add(node.id);
    }
  }
  for (const raw of incoming.edges) {
    check(raw && raw.from && raw.to, 'Each link needs from and to');
    const old = base.edges.find(e => (raw.id && e.id === raw.id) || (e.from === raw.from && e.to === raw.to && (!raw.label || !e.label || e.label === raw.label)));
    if (old) Object.assign(old, Object.fromEntries(Object.entries(raw).filter(([, v]) => v !== undefined)));
    else base.edges.push({ ...raw });
  }
  let flow = validateFlow(base);
  const everythingNew = fresh.size === flow.nodes.length;
  if (args.layout === 'auto' || ((replace || everythingNew) && args.layout !== 'keep')) flow = layoutFlow(flow);
  else if (fresh.size) flow = placeNew(flow, fresh);
  return flow;
}

// Mermaid
const SHAPES = [
  ['([', '])', 'stadium'], ['[(', ')]', 'data'], ['[[', ']]', 'screen'], ['[/', '/]', 'process'], ['[/', '\\]', 'process'],
  ['[\\', '\\]', 'process'], ['[\\', '/]', 'process'], ['((', '))', 'event'], ['{{', '}}', 'system'], ['[', ']', 'process'],
  ['(', ')', 'process'], ['{', '}', 'decision'], ['>', ']', 'note'],
];
const ENDS = /^(end|selesai|finish|done|game\s*over|stop|exit|keluar|tamat|berhenti|leave|quit|die|mati|kalah|menang|win|lose)\b/i;
const decode = s => s.replaceAll('&quot;', '"').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&').replace(/<br\s*\/?>/gi, '\n');
const encode = s => s.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('\n', '<br>');

// Splits one line on ';' outside quotes and brackets (labels may contain entities such as &quot;).
function statements(line) {
  const out = []; let depth = 0; let quoted = false; let start = 0;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (c === '"') quoted = !quoted;
    else if (!quoted && '[({'.includes(c)) depth++;
    else if (!quoted && '])}'.includes(c)) depth = Math.max(0, depth - 1);
    else if (c === ';' && !quoted && depth === 0) { out.push(line.slice(start, i)); start = i + 1; }
  }
  out.push(line.slice(start));
  return out;
}
export function parseMermaid(source) {
  text(source, 200000);
  let direction = 'TB';
  const nodes = new Map(); const edges = []; const laneStack = [];
  const add = (key, label, shape) => {
    safeId(key);
    if (!nodes.has(key)) nodes.set(key, { id: key, label: key, kind: 'process', lane: laneStack.at(-1) || '' });
    const node = nodes.get(key);
    if (label !== undefined) node.label = decode(label);
    if (shape) node.kind = shape;
    return node;
  };
  const parseNode = value => {
    const match = value.match(/^([A-Za-z0-9_-]+)/);
    check(match, `Expected a node id near "${value.slice(0, 40)}"`);
    let rest = value.slice(match[0].length); let label; let shape;
    const spec = SHAPES.find(([open, close]) => rest.startsWith(open) && (rest.indexOf(close, open.length) > 0));
    if (spec) {
      const [open, close, kind] = spec;
      let inner; let after;
      const body = rest.slice(open.length);
      if (body.startsWith('"')) {
        const q = body.indexOf('"', 1); check(q > 0, 'Unclosed quote in a node label');
        inner = body.slice(1, q); const tail = body.slice(q + 1); check(tail.startsWith(close), `Expected ${close} after a quoted label`);
        after = tail.slice(close.length);
      } else {
        const end = body.indexOf(close); inner = body.slice(0, end).trim(); after = body.slice(end + close.length);
      }
      label = inner.replace(/^`|`$/g, ''); shape = kind; rest = after;
    }
    const node = add(match[1], label, shape);
    return { id: node.id, rest: rest.trim() };
  };
  const parseList = value => {
    const list = []; let current = parseNode(value); list.push(current.id);
    while (current.rest.startsWith('&')) { current = parseNode(current.rest.slice(1).trim()); list.push(current.id); }
    return { ids: list, rest: current.rest };
  };
  const parseLink = value => {
    let m = value.match(/^(<)?(--|==|-\.)\s+([^>|-][^|]*?)\s+(-->|==>|\.->|---|===|\.-)/);
    let op; let both; let label = ''; let rest;
    if (m) { both = !!m[1]; op = m[2] + m[4]; label = m[3]; rest = value.slice(m[0].length); }
    else {
      m = value.match(/^(<)?(--[ox](?=\s)|-\.+->|-\.+-|={2,}>|={3,}|-{2,}>|-{3,})/);
      if (!m) return null;
      both = !!m[1]; op = m[2]; rest = value.slice(m[0].length);
    }
    rest = rest.trim();
    if (rest.startsWith('|')) { const end = rest.indexOf('|', 1); check(end > 0, 'Unclosed link label'); label = rest.slice(1, end); rest = rest.slice(end + 1).trim(); }
    const arrow = /[>ox]$/.test(op) ? (both ? 'both' : 'end') : 'none';
    return { label: decode(label.replace(/^"|"$/g, '').trim()), style: op.includes('.') ? 'dashed' : 'solid', arrow, rest };
  };
  for (const raw of source.split(/\r?\n/)) {
    for (const piece of statements(raw)) {
      const s = piece.trim();
      if (!s || s.startsWith('%%')) continue;
      const head = s.match(/^(flowchart|graph)\s+(TD|TB|LR|RL|BT)\b/i);
      if (head) { direction = /LR|RL/i.test(head[2]) ? 'LR' : 'TB'; continue; }
      if (/^(classDef|class|style|linkStyle|click|direction)\b/.test(s)) continue;
      const sub = s.match(/^subgraph\s+(.+)$/);
      if (sub) {
        let spec = sub[1].trim(); let key; let title;
        const withId = spec.match(/^([A-Za-z0-9_-]+)\s*\[\s*"?(.*?)"?\s*\]$/);
        if (withId) { key = withId[1]; title = withId[2]; }
        else { title = spec.replace(/^"|"$/g, ''); key = title.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '').slice(0, 40) || `lane${laneStack.length + 1}`; }
        if (nodes.has(key) && nodes.get(key).kind !== 'lane') key = `${key}_lane`;
        nodes.set(key, { id: key, label: decode(title), kind: 'lane', lane: '' });
        laneStack.push(key); continue;
      }
      if (s === 'end') { laneStack.pop(); continue; }
      let current = parseList(s);
      while (current.rest) {
        const link = parseLink(current.rest);
        check(link, `Unsupported Mermaid syntax: ${s.slice(0, 120)}`);
        const next = parseList(link.rest);
        for (const from of current.ids) for (const to of next.ids) edges.push({ from, to, label: link.label, style: link.style, arrow: link.arrow });
        current = next;
      }
    }
  }
  // Rounded terminators: no incoming link = start, no outgoing link = end, otherwise judge by the words.
  for (const node of nodes.values()) {
    if (node.kind !== 'stadium') continue;
    const into = edges.some(e => e.to === node.id); const out = edges.some(e => e.from === node.id);
    node.kind = !into && out ? 'start' : into && !out ? 'end' : ENDS.test(node.label) ? 'end' : 'start';
  }
  return { direction, nodes: [...nodes.values()], edges };
}
export function fromMermaid(source) {
  const parsed = parseMermaid(source);
  return layoutFlow(validateFlow({ version: 2, direction: parsed.direction, nodes: parsed.nodes, edges: parsed.edges }));
}
export function toMermaid(input) {
  const flow = validateFlow(input);
  const open = { start: ['([', '])'], end: ['([', '])'], decision: ['{', '}'], event: ['((', '))'], system: ['{{', '}}'], data: ['[(', ')]'],
    screen: ['[[', ']]'], note: ['>', ']'], process: ['[', ']'] };
  const define = n => { const [a, b] = open[n.kind] || open.process; return `${n.id}${a}"${encode(n.label || n.id)}"${b}`; };
  const lines = [`flowchart ${flow.direction === 'LR' ? 'LR' : 'TD'}`];
  for (const lane of flow.nodes.filter(n => n.kind === 'lane')) {
    lines.push(`  subgraph ${lane.id}["${encode(lane.label || lane.id)}"]`);
    for (const n of flow.nodes.filter(m => m.lane === lane.id)) lines.push(`    ${define(n)}`);
    lines.push('  end');
  }
  for (const n of flow.nodes.filter(m => m.kind !== 'lane' && !m.lane)) lines.push(`  ${define(n)}`);
  for (const e of flow.edges) {
    const op = e.arrow === 'none' ? (e.style === 'solid' ? '---' : '-.-') : `${e.arrow === 'both' ? '<' : ''}${e.style === 'solid' ? '-->' : '-.->'}`;
    lines.push(`  ${e.from} ${op}${e.label ? `|"${encode(e.label)}"|` : ''} ${e.to}`);
  }
  return lines.join('\n');
}

// Starting points for new boards (also good examples of the style the AI is asked to produce).
export const TEMPLATES = [
  { id: 'blank', name: 'Blank', mermaid: '' },
  { id: 'core_loop', name: 'Core game loop', mermaid: `flowchart TD
  join(["Player joins"]) --> lobby[["Lobby"]]
  lobby --> round["Start round"]
  round --> play["Play: collect / fight / build"]
  play --> win{"Round won?"}
  win -->|Yes| reward["Earn coins & XP"]
  win -->|No| respawn["Respawn"]
  respawn --> play
  reward --> shop[["Shop"]]
  shop --> upgrade["Buy upgrade"]
  upgrade --> round
  reward -.-> save[("Save profile (DataStore)")]
  shop --> leave(["Leave game"])` },
  { id: 'onboarding', name: 'Player onboarding', mermaid: `flowchart TD
  first(["First join"]) --> load["Load profile"]
  load --> isNew{"New player?"}
  isNew -->|Yes| tutorial[["Tutorial screen"]]
  isNew -->|No| hub[["Main hub"]]
  tutorial --> task1["Task 1: move & jump"]
  task1 --> task2["Task 2: first collectible"]
  task2 --> gift["Starter reward"]
  gift --> hub
  hub --> quests["Daily quests"]
  hub --> play(["Play"])` },
  { id: 'client_server', name: 'Client / Server purchase', mermaid: `flowchart LR
  subgraph client["Client"]
    press["Player presses Buy"] --> fire(("BuyItem RemoteEvent"))
    ui[["Update shop UI"]]
  end
  subgraph server["Server"]
    check{"Enough coins?"}
    deduct["Deduct coins"] --> grant["Give item"]
    grant --> save[("Save profile")]
    deny["Send error message"]
  end
  fire --> check
  check -->|Yes| deduct
  check -->|No| deny
  save --> ui
  deny -.-> ui` },
  { id: 'npc_states', name: 'NPC state machine', mermaid: `flowchart TD
  spawn(["Spawn"]) --> idle["Idle"]
  idle -->|"timer"| patrol["Patrol waypoints"]
  patrol --> sees{"Player in range?"}
  sees -->|No| patrol
  sees -->|Yes| chase["Chase player"]
  chase --> close{"Within 5 studs?"}
  close -->|Yes| attack["Attack"]
  close -->|No| lost{"Lost sight?"}
  lost -->|Yes| idle
  lost -->|No| chase
  attack --> dead{"NPC health 0?"}
  dead -->|No| chase
  dead -->|Yes| die(["Die & drop loot"])` },
];
export function templateFlow(id) {
  const template = TEMPLATES.find(t => t.id === id);
  check(template, 'Unknown template');
  return template.mermaid ? fromMermaid(template.mermaid) : emptyFlow();
}

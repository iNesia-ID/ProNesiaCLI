// Membuat pronesia2/tests/fixtures/v1_flow.json dari bridge/flow.mjs v1 (node pronesia2/tests/fixtures/gen_v1_flow.mjs pronesia2/tests/fixtures/v1_flow.json).
import * as m from '../../../bridge/flow.mjs';
import fs from 'node:fs';
const out = { templates: {}, cases: [] };
for (const t of m.TEMPLATES) out.templates[t.id] = m.templateFlow(t.id);
const draw = (current, args) => { const flow = m.applyDraw(current, args); out.cases.push({ current, args, flow }); return flow; };
const first = draw(null, { nodes: [{ id: 'a', label: 'A', kind: 'start' }, { id: 'b', label: 'B' }], edges: [{ from: 'a', to: 'b' }] });
const moved = structuredClone(first); moved.nodes[1].x = 900;
draw(moved, { mode: 'merge', nodes: [{ id: 'b', label: 'B2' }, { id: 'c', label: 'C' }, { id: 'd', label: 'D' }], edges: [{ from: 'b', to: 'c', label: 'lanjut' }, { from: 'd', to: 'd' }], remove: ['a'] });
draw(null, { direction: 'LR', nodes: [
  { id: 'cl', label: 'Client', kind: 'lane' }, { id: 'sv', label: 'Server', kind: 'lane' }, { id: 'empty', label: 'Kosong', kind: 'lane' },
  { id: 'p', label: 'Press', lane: 'cl', kind: 'start' }, { id: 'r', label: 'Remote', kind: 'event', lane: 'cl' }, { id: 'k', label: 'Cek?', kind: 'decision', lane: 'sv' },
  { id: 'ok', label: 'OK', lane: 'sv' }, { id: 'no', label: 'Tolak', lane: 'sv' }, { id: 'n1', label: 'Catatan', kind: 'note' }, { id: 't', label: 'Tabel', kind: 'data', rows: ['a | 1', 'b | 2'] },
], edges: [{ from: 'p', to: 'r' }, { from: 'r', to: 'k' }, { from: 'k', to: 'ok', label: 'Ya' }, { from: 'k', to: 'no', label: 'Tidak' }, { from: 'no', to: 'p', style: 'dashed' }, { from: 'ok', to: 't' }] });
draw(null, { mermaid: 'graph LR\n A -- teks panjang --> B & C\n B ==> D; C -.-> D\n D --o E\n E <-.-> A\n subgraph Grup Satu\n  F{{Sys}} --- G>Catatan]\n end\n F --x A' });
draw(null, { nodes: [{ id: 'x', label: 'X' }, { id: 'y', label: 'Y' }, { id: 'z', label: 'Z' }, { id: 'w', label: 'W' }], edges: [{ from: 'x', to: 'y' }, { from: 'y', to: 'z' }, { from: 'z', to: 'x' }, { from: 'x', to: 'w' }, { from: 'w', to: 'z' }] });
fs.writeFileSync(process.argv[2], JSON.stringify(out, null, 1));

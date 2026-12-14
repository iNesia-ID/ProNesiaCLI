// diff.mjs
// Diff baris (algoritma Myers) untuk tab Changes dan kartu tool di chat: hunk dengan 3 baris konteks dan ringkasan +/-.
const MAX_LINES = 20000; // di atas ini diff dianggap "ganti semua" supaya bridge tidak macet
const MAX_EDITS = 4000;

export function splitLines(text) {
  if (text === null || text === undefined || text === '') return [];
  const lines = String(text).replace(/\r\n/g, '\n').split('\n');
  if (lines.at(-1) === '') lines.pop(); // baris baru di akhir file bukan baris tambahan
  return lines;
}

// Urutan operasi: [{ t: ' ' | '-' | '+', s: baris }]
export function diffLines(before, after) {
  const a = splitLines(before); const b = splitLines(after);
  // Buang awalan dan akhiran yang sama dulu: hampir semua perubahan AI hanya menyentuh sebagian kecil script.
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length; let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) { endA--; endB--; }
  const middle = myers(a.slice(start, endA), b.slice(start, endB));
  return [
    ...a.slice(0, start).map(s => ({ t: ' ', s })),
    ...middle,
    ...a.slice(endA).map(s => ({ t: ' ', s })),
  ];
}

function myers(a, b) {
  const n = a.length; const m = b.length;
  if (!n) return b.map(s => ({ t: '+', s }));
  if (!m) return a.map(s => ({ t: '-', s }));
  const replaceAll = () => [...a.map(s => ({ t: '-', s })), ...b.map(s => ({ t: '+', s }))];
  if (n + m > MAX_LINES) return replaceAll();
  const max = Math.min(n + m, MAX_EDITS);
  const offset = max + 1;
  let v = new Int32Array(2 * max + 3);
  const trace = [];
  for (let d = 0; d <= max; d++) {
    trace.push(v.slice());
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[offset + k - 1] < v[offset + k + 1]) ? v[offset + k + 1] : v[offset + k - 1] + 1;
      let y = x - k;
      while (x < n && y < m && a[x] === b[y]) { x++; y++; }
      v[offset + k] = x;
      if (x >= n && y >= m) return backtrack(trace, a, b, offset, d);
    }
  }
  return replaceAll(); // terlalu banyak beda: tampilkan sebagai ganti blok
}

function backtrack(trace, a, b, offset, depth) {
  const out = [];
  let x = a.length; let y = b.length;
  for (let d = depth; d > 0; d--) {
    const v = trace[d];
    const k = x - y;
    const prevK = k === -d || (k !== d && v[offset + k - 1] < v[offset + k + 1]) ? k + 1 : k - 1;
    const prevX = v[offset + prevK]; const prevY = prevX - prevK;
    while (x > prevX && y > prevY) { out.push({ t: ' ', s: a[x - 1] }); x--; y--; }
    if (x === prevX) out.push({ t: '+', s: b[y - 1] }); else out.push({ t: '-', s: a[x - 1] });
    x = prevX; y = prevY;
  }
  while (x > 0 && y > 0) { out.push({ t: ' ', s: a[x - 1] }); x--; y--; }
  return out.reverse();
}

// Hunk bergaya unified diff: { oldStart, oldLines, newStart, newLines, lines }. Dua perubahan yang dipisah
// paling banyak 2*context baris yang sama digabung menjadi satu hunk.
export function hunks(ops, context = 3) {
  const positions = []; let oldLine = 1; let newLine = 1;
  for (const op of ops) { positions.push([oldLine, newLine]); if (op.t !== '+') oldLine++; if (op.t !== '-') newLine++; }
  const changes = [];
  ops.forEach((op, index) => { if (op.t !== ' ') changes.push(index); });
  const groups = [];
  for (const index of changes) {
    const last = groups.at(-1);
    if (last && index - last.to - 1 <= context * 2) last.to = index; else groups.push({ from: index, to: index });
  }
  return groups.map(group => {
    const from = Math.max(0, group.from - context); const to = Math.min(ops.length - 1, group.to + context);
    const hunk = { oldStart: positions[from][0], newStart: positions[from][1], oldLines: 0, newLines: 0, lines: [] };
    for (let i = from; i <= to; i++) push(hunk, ops[i]);
    return hunk;
  });
}
function push(hunk, op) {
  hunk.lines.push(op);
  if (op.t !== '+') hunk.oldLines++;
  if (op.t !== '-') hunk.newLines++;
}

export function stats(ops) {
  let added = 0; let removed = 0;
  for (const op of ops) { if (op.t === '+') added++; else if (op.t === '-') removed++; }
  return { added, removed };
}

// Diff lengkap untuk satu usulan perubahan (dipakai /changes/detail dan ringkasan kartu tool).
export function changeDiff(change) {
  const before = change.kind === 'create_instance' ? '' : change.expectedSource ?? '';
  const ops = diffLines(before, change.source ?? '');
  return { ...stats(ops), hunks: hunks(ops) };
}
export function statLabel({ added, removed }) { return `+${added} -${removed}`; }

// Teks unified diff (untuk ekspor / tes).
export function unified(diff) {
  return diff.hunks.map(h => [`@@ -${h.oldStart},${h.oldLines} +${h.newStart},${h.newLines} @@`, ...h.lines.map(l => l.t + l.s)].join('\n')).join('\n');
}

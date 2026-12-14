import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { atomic, check, text, id, safeId } from './store.mjs';

const CHUNK = 400000;
const MAX_UPLOAD = 60 * 1024 * 1024;
const KEEP_AUTO = 20;
const KEEP_MANUAL = 50;
const KEEP_ANSWERS = 50; // catatan "Batalkan jawaban ini" per place

export class Snapshots {
  constructor(store) { this.store = store; this.uploads = new Map(); }
  dir(project) { const dir = path.join(this.store.project(project), 'snapshots'); fs.mkdirSync(path.join(dir, 'objects'), { recursive: true }); return dir; }
  manifests(project) {
    const dir = this.dir(project); const rows = [];
    for (const name of fs.readdirSync(dir)) {
      if (!name.endsWith('.json')) continue;
      try { rows.push(JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8'))); } catch { /* skip damaged */ }
    }
    return rows.sort((a, b) => String(b.at).localeCompare(String(a.at)));
  }
  list(project) {
    return { snapshots: this.manifests(project).map(({ scripts, ...meta }) => ({ ...meta, count: scripts.length })) };
  }
  chunk(project, { upload, index, data }) {
    check(typeof upload === 'string' && /^[\w-]{8,64}$/.test(upload), 'Invalid upload id');
    check(Number.isInteger(index) && index >= 0 && index < 400, 'Invalid chunk index');
    text(data, CHUNK + 1000);
    let row = this.uploads.get(upload);
    if (!row) { row = { project, parts: [], size: 0, at: Date.now() }; this.uploads.set(upload, row); }
    check(row.project === project, 'Upload belongs to another project');
    // A resent chunk (client retry) replaces the earlier copy instead of being counted twice.
    row.size += data.length - (typeof row.parts[index] === 'string' ? row.parts[index].length : 0); row.parts[index] = data;
    check(row.size <= MAX_UPLOAD, 'Snapshot too large');
    for (const [key, old] of this.uploads) if (Date.now() - old.at > 10 * 60000) this.uploads.delete(key);
    return { received: index };
  }
  // Joins an uploaded body (all chunks) and parses it.
  take(project, upload, total) {
    const row = this.uploads.get(upload); check(row?.project === project, 'Upload not found');
    check(Number.isInteger(total) && total === row.parts.length && Array.from(row.parts).every(p => typeof p === 'string'), 'Snapshot upload incomplete');
    this.uploads.delete(upload);
    return JSON.parse(row.parts.join(''));
  }
  // Stores one source in objects/ (content-addressed) and returns its hash; null stays null (script did not exist).
  object(project, source) {
    if (source === null || source === undefined) return null;
    source = text(source, 4000000);
    const hash = crypto.createHash('sha256').update(source).digest('hex');
    const file = path.join(this.dir(project), 'objects', `${hash}.luau`);
    if (!fs.existsSync(file)) atomic(file, source);
    return hash;
  }
  commit(project, { upload, total, label, auto }) {
    const body = this.take(project, upload, total);
    check(Array.isArray(body.scripts) && body.scripts.length <= 20000, 'Invalid snapshot');
    const dir = this.dir(project); let bytes = 0;
    const scripts = body.scripts.map(s => {
      validScript(s);
      const source = text(s.source ?? '', 4000000);
      bytes += Buffer.byteLength(source);
      return { path: s.path, className: s.className, nth: Number.isInteger(s.nth) ? s.nth : 1, hash: this.object(project, source), lines: source.split('\n').length };
    });
    const manifest = { id: id(), at: new Date().toISOString(), label: text(label || (auto ? 'Before AI task' : 'Snapshot'), 120).trim() || 'Snapshot',
      auto: auto === true, bytes, scripts };
    atomic(path.join(dir, `${manifest.id}.json`), JSON.stringify(manifest));
    this.prune(project);
    const { scripts: _, ...meta } = manifest;
    return { snapshot: { ...meta, count: scripts.length } };
  }

  // Undo per jawaban AI: script yang disentuh satu jawaban (sumber sebelum dan sesudah) dan instance yang dibuatnya.
  // Disimpan terpisah dari daftar snapshot (snapshots/answers), memakai objects/ yang sama.
  answersDir(project) { const dir = path.join(this.dir(project), 'answers'); fs.mkdirSync(dir, { recursive: true }); return dir; }
  answerManifests(project) {
    const dir = this.answersDir(project); const rows = [];
    for (const name of fs.readdirSync(dir)) {
      if (!name.endsWith('.json')) continue;
      try { rows.push(JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8'))); } catch { /* skip damaged */ }
    }
    return rows.sort((a, b) => String(b.at).localeCompare(String(a.at)));
  }
  commitAnswer(project, { upload, total, chatId, label }) {
    const body = this.take(project, upload, total);
    check(Array.isArray(body.scripts) && body.scripts.length <= 5000, 'Invalid answer record');
    check(Array.isArray(body.created || []) && (body.created || []).length <= 5000, 'Invalid answer record');
    const scripts = body.scripts.map(s => {
      validScript(s);
      check(s.before !== undefined || s.after !== undefined, 'Script needs a before or after source');
      return { path: s.path, className: s.className, nth: Number.isInteger(s.nth) ? s.nth : 1,
        before: this.object(project, s.before ?? null), after: this.object(project, s.after ?? null) };
    });
    const created = (body.created || []).map(c => {
      check(Array.isArray(c.path) && c.path.length >= 2 && c.path.length <= 40 && c.path.every(p => typeof p === 'string' && p.length <= 200), 'Invalid instance path');
      check(typeof c.className === 'string' && /^\w{1,80}$/.test(c.className), 'Invalid class name');
      return { path: c.path, className: c.className, nth: Number.isInteger(c.nth) ? c.nth : 1 };
    });
    const record = { id: id(), at: new Date().toISOString(), chatId: typeof chatId === 'string' ? safeId(chatId) : null,
      label: text(label || 'AI answer', 120).trim() || 'AI answer', undone: false, scripts, created };
    atomic(path.join(this.answersDir(project), `${record.id}.json`), JSON.stringify(record));
    const rows = this.answerManifests(project);
    for (const row of rows.slice(KEEP_ANSWERS)) fs.rmSync(path.join(this.answersDir(project), `${row.id}.json`), { force: true });
    if (rows.length > KEEP_ANSWERS) this.collect(project);
    return { answer: { id: record.id, scripts: scripts.length, created: created.length } };
  }
  answer(project, answerId) {
    safeId(answerId);
    const file = path.join(this.answersDir(project), `${answerId}.json`); check(fs.existsSync(file), 'This answer can no longer be undone (its record was removed)');
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  }
  // Catatan lengkap (dengan sumber) sebagai JSON, dikirim per potongan seperti get().
  getAnswer(project, { id: answerId, offset = 0 }) {
    const record = this.answer(project, answerId);
    const read = hash => hash ? fs.readFileSync(path.join(this.dir(project), 'objects', `${hash}.luau`), 'utf8') : null;
    const full = JSON.stringify({ ...record, scripts: record.scripts.map(s => ({ ...s, before: read(s.before), after: read(s.after) })) });
    return slice(full, offset);
  }
  markAnswer(project, answerId, undone) {
    const record = this.answer(project, answerId);
    record.undone = undone === true; record.undoneAt = record.undone ? new Date().toISOString() : null;
    atomic(path.join(this.answersDir(project), `${record.id}.json`), JSON.stringify(record));
    return { id: record.id, undone: record.undone };
  }
  // Full snapshot (with sources) as JSON text, served in chunks.
  get(project, { id: snapshotId, offset = 0 }) {
    safeId(snapshotId);
    const dir = this.dir(project); const file = path.join(dir, `${snapshotId}.json`);
    check(fs.existsSync(file), 'Snapshot not found');
    const manifest = JSON.parse(fs.readFileSync(file, 'utf8'));
    const full = JSON.stringify({ id: manifest.id, label: manifest.label, at: manifest.at, scripts: manifest.scripts.map(s => ({
      path: s.path, className: s.className, nth: s.nth, source: fs.readFileSync(path.join(dir, 'objects', `${s.hash}.luau`), 'utf8') })) });
    return slice(full, offset);
  }
  remove(project, snapshotId) {
    safeId(snapshotId);
    const file = path.join(this.dir(project), `${snapshotId}.json`);
    if (fs.existsSync(file)) fs.rmSync(file);
    this.collect(project);
    return this.list(project);
  }
  rename(project, snapshotId, label) {
    safeId(snapshotId);
    const file = path.join(this.dir(project), `${snapshotId}.json`); check(fs.existsSync(file), 'Snapshot not found');
    const manifest = JSON.parse(fs.readFileSync(file, 'utf8'));
    manifest.label = text(label, 120).trim() || manifest.label; manifest.auto = false;
    atomic(file, JSON.stringify(manifest));
    return this.list(project);
  }
  prune(project) {
    const rows = this.manifests(project); let autos = 0; let manual = 0;
    for (const row of rows) {
      const keep = row.auto ? ++autos <= KEEP_AUTO : ++manual <= KEEP_MANUAL;
      if (!keep) fs.rmSync(path.join(this.dir(project), `${row.id}.json`), { force: true });
    }
    this.collect(project);
  }
  // Deletes stored sources no snapshot refers to any more.
  collect(project) {
    const used = new Set(this.manifests(project).flatMap(m => m.scripts.map(s => s.hash)));
    for (const record of this.answerManifests(project)) for (const s of record.scripts) { used.add(s.before); used.add(s.after); }
    const objects = path.join(this.dir(project), 'objects');
    for (const name of fs.readdirSync(objects)) if (!used.has(name.replace(/\.luau$/, ''))) fs.rmSync(path.join(objects, name), { force: true });
  }
}
function validScript(s) {
  check(Array.isArray(s?.path) && s.path.length >= 1 && s.path.length <= 40 && s.path.every(p => typeof p === 'string' && p.length <= 200), 'Invalid script path');
  check(['Script', 'LocalScript', 'ModuleScript'].includes(s.className), 'Invalid script class');
}
function slice(full, offset) {
  const start = Math.max(0, Number(offset) || 0);
  let end = Math.min(full.length, start + CHUNK);
  // Never split an emoji (surrogate pair) between two chunks.
  if (end < full.length && /[\uD800-\uDBFF]/.test(full[end - 1])) end -= 1;
  const data = full.slice(start, end);
  return { data, next: start + data.length < full.length ? start + data.length : null, total: full.length };
}

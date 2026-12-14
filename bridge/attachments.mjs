import fs from 'node:fs';
import path from 'node:path';
import { check, id, safeId, text, atomic } from './store.mjs';

const CHUNK = 400000;
const MAX_IMAGE = 5 * 1024 * 1024;     // provider limit for one image (Anthropic: 5 MB)
const MAX_PDF = 20 * 1024 * 1024;
const MAX_TEXT = 4 * 1024 * 1024;
export const INLINE_PER_FILE = 20000;   // characters of a text file put straight into the message
export const INLINE_TOTAL = 60000;
export const MAX_ATTACHMENTS = 10;
const IMAGE_TYPES = [
  { mime: 'image/png', ext: 'png', test: b => b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e && b[3] === 0x47 },
  { mime: 'image/jpeg', ext: 'jpg', test: b => b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff },
  { mime: 'image/webp', ext: 'webp', test: b => b.toString('latin1', 0, 4) === 'RIFF' && b.toString('latin1', 8, 12) === 'WEBP' },
  { mime: 'image/gif', ext: 'gif', test: b => b.toString('latin1', 0, 4) === 'GIF8' },
];

export function cleanName(value) {
  const base = String(value || 'file').split(/[\\/]/).pop();
  const name = base.replace(/[^\w .()\-+@#&,']+/g, '_').replace(/^[ .]+/, '').trim().slice(0, 120);
  return name || 'file';
}
function kb(bytes) { return bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`; }

export class Attachments {
  constructor(store, screens) { this.store = store; this.screens = screens; this.uploads = new Map(); }
  dir(project) { const dir = path.join(this.store.project(project), 'attachments'); fs.mkdirSync(dir, { recursive: true }); return dir; }

  chunk(project, { upload, index, data }) {
    check(typeof upload === 'string' && /^[\w-]{8,64}$/.test(upload), 'Invalid upload id');
    check(Number.isInteger(index) && index >= 0 && index < 200, 'Invalid chunk index');
    text(data, CHUNK + 1000);
    check(/^[A-Za-z0-9+/=]*$/.test(data), 'Upload data must be base64');
    let row = this.uploads.get(upload);
    if (!row) { row = { project, parts: [], size: 0, at: Date.now() }; this.uploads.set(upload, row); }
    check(row.project === project, 'Upload belongs to another project');
    // A resent chunk (client retry) replaces the earlier copy instead of being counted twice.
    row.size += data.length - (typeof row.parts[index] === 'string' ? row.parts[index].length : 0); row.parts[index] = data;
    check(row.size <= Math.ceil(MAX_PDF * 4 / 3) + 8, 'File too large (max 20 MB)');
    for (const [key, old] of this.uploads) if (Date.now() - old.at > 10 * 60000) this.uploads.delete(key);
    return { received: index };
  }

  commit(project, { upload, total, name }) {
    const row = this.uploads.get(upload); check(row?.project === project, 'Upload not found');
    check(Number.isInteger(total) && total === row.parts.length && Array.from(row.parts).every(p => typeof p === 'string'), 'Upload incomplete');
    this.uploads.delete(upload);
    return this.add(project, cleanName(name), Buffer.from(row.parts.join(''), 'base64'));
  }

  // Stores one file and returns its metadata ({ id, name, kind, mimeType, size, file, ... }).
  add(project, name, bytes) {
    check(bytes.length > 0, 'The file is empty');
    const image = IMAGE_TYPES.find(t => t.test(bytes));
    let meta;
    if (image) {
      check(bytes.length <= MAX_IMAGE, `Image too large (${kb(bytes.length)}; max 5 MB). Save it smaller or as JPG.`);
      const shot = this.screens.save(project, { mimeType: image.mime, data: bytes.toString('base64') });
      meta = { id: shot.id, kind: 'image', mimeType: image.mime, file: shot.file };
    } else if (bytes.toString('latin1', 0, 5) === '%PDF-') {
      check(bytes.length <= MAX_PDF, `PDF too large (${kb(bytes.length)}; max 20 MB)`);
      const key = id(); const file = path.join(this.dir(project), `${key}.pdf`);
      fs.writeFileSync(file, bytes);
      meta = { id: key, kind: 'pdf', mimeType: 'application/pdf', file };
    } else {
      check(bytes.length <= MAX_TEXT, `Text file too large (${kb(bytes.length)}; max 4 MB)`);
      const sample = bytes.subarray(0, 65536);
      check(!sample.includes(0), `"${name}" is not a text file. Attach images (png/jpg/webp/gif), PDF or text/code files (txt, md, lua, json, csv…).`);
      let content = bytes.toString('utf8');
      if (content.charCodeAt(0) === 0xfeff) content = content.slice(1);
      const broken = (content.match(/�/g) || []).length;
      check(broken < Math.max(8, content.length / 200), `"${name}" is not UTF-8 text. Save it as UTF-8, or attach it as an image/PDF.`);
      content = content.replace(/\r\n?/g, '\n');
      const key = id(); const file = path.join(this.dir(project), `${key}.txt`);
      fs.writeFileSync(file, content);
      meta = { id: key, kind: 'text', mimeType: 'text/plain', file, lines: content.split('\n').length, chars: content.length };
    }
    meta = { ...meta, name, size: bytes.length, sizeLabel: kb(bytes.length), at: new Date().toISOString() };
    atomic(path.join(this.dir(project), `${meta.id}.json`), JSON.stringify(meta));
    return meta;
  }

  meta(project, key) {
    const file = path.join(this.dir(project), `${safeId(key)}.json`);
    check(fs.existsSync(file), 'Attachment not found');
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  }
  textOf(project, key) {
    const meta = this.meta(project, key); check(meta.kind === 'text', 'Not a text attachment');
    return fs.readFileSync(path.join(this.dir(project), `${meta.id}.txt`), 'utf8');
  }
  pdfData(project, key) {
    const meta = this.meta(project, key); check(meta.kind === 'pdf', 'Not a PDF attachment');
    return fs.readFileSync(path.join(this.dir(project), `${meta.id}.pdf`)).toString('base64');
  }

  // read_attachment tool: lines of an attached text file.
  read(project, key, startLine = 1, lineCount = 300) {
    const meta = this.meta(project, safeId(String(key)));
    if (meta.kind === 'image') return `"${meta.name}" is an image; it is shown with the user's message.`;
    if (meta.kind === 'pdf') return `"${meta.name}" is a PDF; it is shown with the user's message when the provider can read PDFs.`;
    const lines = this.textOf(project, meta.id).split('\n');
    const start = Math.max(1, Math.floor(Number(startLine) || 1));
    const count = Math.max(1, Math.min(600, Math.floor(Number(lineCount) || 300)));
    const slice = lines.slice(start - 1, start - 1 + count);
    const end = start + slice.length - 1;
    return `${meta.name} lines ${start}-${end} of ${lines.length}:\n${slice.join('\n')}` +
      (end < lines.length ? `\n…(more: read_attachment id "${meta.id}" startLine ${end + 1})` : '');
  }

  // Turns attachment ids into the stored user message: text files inlined (bounded), images and PDFs referenced.
  compose(project, ids, message) {
    check(Array.isArray(ids) && ids.length <= MAX_ATTACHMENTS, `Up to ${MAX_ATTACHMENTS} attachments per message`);
    const metas = ids.map(key => this.meta(project, safeId(String(key))));
    let budget = INLINE_TOTAL;
    const parts = [message.trim() || 'Use the attached reference files.'];
    const images = []; const docs = [];
    const notes = [];
    for (const meta of metas) {
      if (meta.kind === 'image') { images.push({ id: meta.id, mimeType: meta.mimeType }); notes.push(`image "${meta.name}" (use attachment:${meta.id} as an Image in GUIs)`); }
      else if (meta.kind === 'pdf') { docs.push({ id: meta.id, name: meta.name, mimeType: 'application/pdf' }); notes.push(`PDF "${meta.name}"`); }
      else {
        const content = this.textOf(project, meta.id);
        const take = Math.max(0, Math.min(INLINE_PER_FILE, budget));
        budget -= take;
        const shown = content.slice(0, take);
        const shownLines = shown ? shown.split('\n').length : 0;
        let block = `\n\n<attached_file name="${meta.name}" id="${meta.id}" lines="${meta.lines}">\n${shown}`;
        if (shown.length < content.length) block += `\n…(only lines 1-${shownLines} shown — call read_attachment with id "${meta.id}" and startLine ${shownLines + 1} for the rest)`;
        block += '\n</attached_file>';
        parts.push(block);
        notes.push(`file "${meta.name}"`);
      }
    }
    if (images.length || docs.length) parts.push(`\n\n(Attached for reference: ${notes.filter(n => !n.startsWith('file')).join(', ')} — shown with this message.)`);
    if (images.length) parts.push('\n(If this is a build request: analyse the image first, make the task list with update_tasks, build it part by part as a faithful replica, then compare a screenshot with the image and fix the differences.)');
    return {
      content: parts.join(''),
      display: message.trim(),
      images, docs,
      attachments: metas.map(m => ({ id: m.id, name: m.name, kind: m.kind, sizeLabel: m.sizeLabel })),
    };
  }
}

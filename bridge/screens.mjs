import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { createRequire } from 'node:module';
import { check, id, safeId } from './store.mjs';

const require = createRequire(import.meta.url);
const decodeJpeg = require('./vendor/jpeg-decoder.cjs');
const KEEP = 150; // screenshots and attached reference images
const EXT = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/jpg': 'jpg', 'image/webp': 'webp', 'image/gif': 'gif' };

export class Screens {
  constructor(store) { this.store = store; }
  dir(project) { const dir = path.join(this.store.project(project), 'screens'); fs.mkdirSync(dir, { recursive: true }); return dir; }
  save(project, image) {
    const ext = EXT[image.mimeType] || 'png';
    const key = id(); const file = path.join(this.dir(project), `${key}.${ext}`);
    fs.writeFileSync(file, Buffer.from(image.data, 'base64'));
    this.prune(project);
    return { id: key, file, mimeType: image.mimeType || 'image/png' };
  }
  file(project, key) {
    safeId(key);
    const name = fs.readdirSync(this.dir(project)).find(n => n.startsWith(`${key}.`));
    check(name, 'Screenshot not found (older ones are cleaned up)');
    return path.join(this.dir(project), name);
  }
  read(project, key) {
    const file = this.file(project, key);
    const ext = path.extname(file).slice(1);
    return { mimeType: ext === 'jpg' ? 'image/jpeg' : `image/${ext}`, data: fs.readFileSync(file).toString('base64') };
  }
  prune(project) {
    const dir = this.dir(project);
    const files = fs.readdirSync(dir).map(n => ({ n, t: fs.statSync(path.join(dir, n)).mtimeMs })).sort((a, b) => b.t - a.t);
    for (const old of files.slice(KEEP)) fs.rmSync(path.join(dir, old.n), { force: true });
  }
  // Small RGBA preview (box-filtered to at most maxWidth) as base64.
  pixels(project, key, maxWidth = 480) {
    const file = this.file(project, key);
    const bytes = fs.readFileSync(file);
    const png = bytes[0] === 0x89 && bytes[1] === 0x50; const jpeg = bytes[0] === 0xff && bytes[1] === 0xd8;
    check(png || jpeg, 'No preview for this image type (the AI still sees it)');
    const image = png ? decodePng(bytes) : decodeJpeg(bytes, { formatAsRGBA: true, useTArray: true, maxMemoryUsageInMB: 256 });
    const width = Math.max(1, Math.min(Math.floor(maxWidth) || 480, 1024, image.width));
    return { width, ...resize(image, width), file };
  }
}

function resize(image, width) {
  const scale = image.width / width;
  const height = Math.max(1, Math.round(image.height / scale));
  const out = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y++) {
    const y0 = Math.floor(y * scale); const y1 = Math.min(image.height, Math.max(y0 + 1, Math.floor((y + 1) * scale)));
    for (let x = 0; x < width; x++) {
      const x0 = Math.floor(x * scale); const x1 = Math.min(image.width, Math.max(x0 + 1, Math.floor((x + 1) * scale)));
      let r = 0; let g = 0; let b = 0; let a = 0; let n = 0;
      for (let yy = y0; yy < y1; yy++) for (let xx = x0; xx < x1; xx++) {
        const i = (yy * image.width + xx) * 4; r += image.data[i]; g += image.data[i + 1]; b += image.data[i + 2]; a += image.data[i + 3]; n++;
      }
      const o = (y * width + x) * 4; out[o] = r / n; out[o + 1] = g / n; out[o + 2] = b / n; out[o + 3] = a / n;
    }
  }
  return { height, data: out.toString('base64') };
}

// Minimal PNG decoder: greyscale, RGB, palette, grey+alpha and RGBA at 1-16 bits, non-interlaced.
export function decodePng(bytes) {
  let offset = 8; let width = 0; let height = 0; let type = 0; let depth = 0; let interlace = 0; const chunks = [];
  let palette = null; let trns = null;
  while (offset < bytes.length) {
    const length = bytes.readUInt32BE(offset); const kind = bytes.toString('ascii', offset + 4, offset + 8);
    const data = bytes.subarray(offset + 8, offset + 8 + length);
    if (kind === 'IHDR') { width = data.readUInt32BE(0); height = data.readUInt32BE(4); depth = data[8]; type = data[9]; interlace = data[12]; }
    else if (kind === 'PLTE') palette = data;
    else if (kind === 'tRNS') trns = data;
    else if (kind === 'IDAT') chunks.push(data);
    else if (kind === 'IEND') break;
    offset += 12 + length;
  }
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[type];
  check(channels && [1, 2, 4, 8, 16].includes(depth) && !interlace && (type !== 3 || palette), 'Unsupported PNG format (interlaced)');
  check(width * height <= 40e6, 'Image too large to preview');
  const raw = zlib.inflateSync(Buffer.concat(chunks));
  const bpp = Math.max(1, (channels * depth) >> 3);          // bytes per pixel for filtering
  const stride = Math.ceil(width * channels * depth / 8); const rows = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)]; const row = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    for (let x = 0; x < stride; x++) {
      const left = x >= bpp ? rows[y * stride + x - bpp] : 0;
      const up = y > 0 ? rows[(y - 1) * stride + x] : 0;
      const corner = x >= bpp && y > 0 ? rows[(y - 1) * stride + x - bpp] : 0;
      let value = row[x];
      if (filter === 1) value += left;
      else if (filter === 2) value += up;
      else if (filter === 3) value += (left + up) >> 1;
      else if (filter === 4) { const p = left + up - corner; const pa = Math.abs(p - left); const pb = Math.abs(p - up); const pc = Math.abs(p - corner); value += pa <= pb && pa <= pc ? left : pb <= pc ? up : corner; }
      rows[y * stride + x] = value & 255;
    }
  }
  const max = (1 << Math.min(depth, 8)) - 1;
  const sample = (y, i) => {                                   // i-th sample in row y, scaled to 0-255 (palette: raw index)
    if (depth === 16) return rows[y * stride + i * 2];
    if (depth === 8) return rows[y * stride + i];
    const bit = i * depth; const byte = rows[y * stride + (bit >> 3)];
    const value = (byte >> (8 - depth - (bit & 7))) & max;
    return type === 3 ? value : Math.round(value * 255 / max);
  };
  const data = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const s = x * channels; const d = (y * width + x) * 4;
    if (type === 3) {
      const index = sample(y, s);
      data[d] = palette[index * 3] || 0; data[d + 1] = palette[index * 3 + 1] || 0; data[d + 2] = palette[index * 3 + 2] || 0;
      data[d + 3] = trns && index < trns.length ? trns[index] : 255;
    } else if (channels >= 3) {
      data[d] = sample(y, s); data[d + 1] = sample(y, s + 1); data[d + 2] = sample(y, s + 2); data[d + 3] = channels === 4 ? sample(y, s + 3) : 255;
    } else {
      data[d] = data[d + 1] = data[d + 2] = sample(y, s); data[d + 3] = channels === 2 ? sample(y, s + 1) : 255;
    }
  }
  return { width, height, data };
}

import { check } from './store.mjs';

const API = 'https://api.figma.com/v1';
const MAX_NODES = 1500;
const MAX_IMAGE = 5 * 1024 * 1024;

// https://www.figma.com/design/<key>/Name?node-id=1-2  (also /file/, /proto/, /board/, branch links)
export function parseFigmaUrl(input) {
  const text = String(input || '').trim();
  const branch = text.match(/figma\.com\/(?:design|file|proto|board)\/[\w-]+\/branch\/([\w-]+)/i);
  const main = text.match(/figma\.com\/(?:design|file|proto|board)\/([\w-]+)/i);
  const key = branch?.[1] || main?.[1] || (/^[A-Za-z0-9]{6,64}$/.test(text) ? text : null);
  const node = text.match(/[?&]node-id=([\w%:-]+)/i)?.[1];
  return { fileKey: key, nodeId: node ? decodeURIComponent(node).replace(/-/g, ':') : null };
}

const hex = c => '#' + [c.r, c.g, c.b].map(v => Math.round((v ?? 0) * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
const round = v => (typeof v === 'number' ? Math.round(v * 100) / 100 : v);

function paint(p) {
  if (p.visible === false) return null;
  if (p.type === 'SOLID') return { solid: hex(p.color), opacity: round((p.opacity ?? 1) * (p.color?.a ?? 1)) };
  if (p.type?.startsWith('GRADIENT')) {
    const [a, b] = p.gradientHandlePositions || [];
    const rotation = a && b ? Math.round(Math.atan2(b.y - a.y, b.x - a.x) * 180 / Math.PI) : 0;
    return { gradient: p.type.replace('GRADIENT_', '').toLowerCase(), rotation, stops: (p.gradientStops || []).map(s => [round(s.position), hex(s.color), round(s.color?.a ?? 1)]), opacity: round(p.opacity ?? 1) };
  }
  if (p.type === 'IMAGE') return { image: p.imageRef, scaleMode: p.scaleMode };
  return { type: p.type };
}

// Compact layer tree with what an rbxui rebuild needs; positions are relative to the frame's top-left.
export function simplify(root) {
  let count = 0;
  const origin = root.absoluteBoundingBox || { x: 0, y: 0 };
  const walk = (n, depth) => {
    if (++count > MAX_NODES) return null;
    if (n.visible === false) return null;
    const box = n.absoluteBoundingBox;
    const out = { id: n.id, name: n.name, type: n.type };
    if (box) Object.assign(out, { x: round(box.x - origin.x), y: round(box.y - origin.y), w: round(box.width), h: round(box.height) });
    if (n.rotation) out.rotation = round(n.rotation * 180 / Math.PI);
    if (n.opacity !== undefined && n.opacity < 1) out.opacity = round(n.opacity);
    const fills = (n.fills || []).map(paint).filter(Boolean); if (fills.length) out.fills = fills;
    const strokes = (n.strokes || []).map(paint).filter(Boolean);
    if (strokes.length) { out.strokes = strokes; out.strokeWeight = n.strokeWeight; out.strokeAlign = n.strokeAlign; }
    if (n.cornerRadius) out.cornerRadius = n.cornerRadius;
    if (n.rectangleCornerRadii) out.cornerRadii = n.rectangleCornerRadii;
    const effects = (n.effects || []).filter(e => e.visible !== false).map(e => ({ type: e.type, color: e.color ? hex(e.color) : undefined, opacity: e.color ? round(e.color.a) : undefined, offset: e.offset, radius: e.radius }));
    if (effects.length) out.effects = effects;
    if (n.layoutMode && n.layoutMode !== 'NONE') {
      Object.assign(out, { layout: n.layoutMode, gap: n.itemSpacing, padding: [n.paddingTop || 0, n.paddingRight || 0, n.paddingBottom || 0, n.paddingLeft || 0],
        mainAlign: n.primaryAxisAlignItems, crossAlign: n.counterAxisAlignItems, wrap: n.layoutWrap === 'WRAP' || undefined });
    }
    if (n.layoutSizingHorizontal) out.sizing = [n.layoutSizingHorizontal, n.layoutSizingVertical];
    if (n.layoutPositioning === 'ABSOLUTE') out.absolute = true;
    if (n.constraints) out.constraints = [n.constraints.horizontal, n.constraints.vertical];
    if (n.clipsContent) out.clips = true;
    if (n.type === 'TEXT') {
      const s = n.style || {};
      Object.assign(out, { text: String(n.characters || '').slice(0, 2000), font: s.fontFamily, weight: s.fontWeight, italic: s.italic || undefined, size: s.fontSize,
        align: [s.textAlignHorizontal, s.textAlignVertical], lineHeight: s.lineHeightPx ? round(s.lineHeightPx) : undefined, case: s.textCase, autoResize: s.textAutoResize });
    }
    if (n.children?.length && depth < 40) {
      const kids = n.children.map(c => walk(c, depth + 1)).filter(Boolean);
      if (kids.length) out.children = kids;
    }
    return out;
  };
  const tree = walk(root, 0);
  return { tree, truncated: count > MAX_NODES };
}

export class FigmaApi {
  constructor(token, fetchImpl = fetch) { this.token = token; this.fetch = fetchImpl; }
  async get(path) {
    const response = await this.fetch(API + path, { headers: { 'X-Figma-Token': this.token }, signal: AbortSignal.timeout(60000) });
    const text = await response.text();
    if (response.status === 403) throw new Error('Figma refused the token (403): check it is valid and has file read access.');
    if (response.status === 404) throw new Error('Figma file or frame not found (404): check the link and that this account can open the file.');
    if (response.status === 429) throw new Error('Figma rate limit reached (429): wait a minute and try again.');
    if (!response.ok) throw new Error(`Figma API ${response.status}: ${text.slice(0, 200)}`);
    return JSON.parse(text);
  }
  me() { return this.get('/me'); }
  async download(url) {
    const response = await this.fetch(url, { signal: AbortSignal.timeout(60000) });
    check(response.ok, `Could not download the Figma render (${response.status})`);
    const bytes = Buffer.from(await response.arrayBuffer());
    check(bytes.length <= MAX_IMAGE, 'Figma render is larger than 5 MB: export at a smaller scale');
    return { mimeType: 'image/png', data: bytes.toString('base64') };
  }
  async render(fileKey, ids, scale) {
    const result = await this.get(`/images/${fileKey}?ids=${encodeURIComponent(ids.join(','))}&format=png&scale=${scale}`);
    check(!result.err, `Figma render failed: ${result.err}`);
    return result.images || {};
  }
}

const target = args => {
  const parsed = parseFigmaUrl(args.url || args.fileKey);
  const fileKey = parsed.fileKey; const nodeId = (args.nodeId ? String(args.nodeId).replace(/-/g, ':') : null) || parsed.nodeId;
  check(fileKey, 'Give the Figma link (figma.com/design/…) or the file key');
  return { fileKey, nodeId };
};

export const FIGMA_TOOLS = [
  { name: 'list_frames', description: 'List the pages and top-level frames of a Figma file (ids, names, sizes). Use when the link has no node-id or to find a screen by name.',
    inputSchema: { type: 'object', properties: { url: { type: 'string', description: 'Figma file link (or file key)' } }, required: ['url'] } },
  { name: 'get_frame', description: 'Read one Figma frame for rebuilding it in Roblox: a PNG render of the frame (shown to you, saved as attachment:<id>) and its layer tree — position/size relative to the frame, auto-layout (layout, gap, padding, alignment, sizing), fills (solid/gradient/image), strokes, corner radius, effects, text (characters, font, weight, size, alignment). Pass the link with node-id.',
    inputSchema: { type: 'object', properties: { url: { type: 'string', description: 'Figma link with ?node-id=…' }, nodeId: { type: 'string', description: 'Optional node id like 12:34 if not in the link' } }, required: ['url'] } },
  { name: 'export_images', description: 'Render Figma layers (icons, illustrations, image fills) as PNGs saved on this PC; returns attachment:<id> values to use as Image in rbxui (ui_install uploads them to Roblox). Up to 10 nodes per call.',
    inputSchema: { type: 'object', properties: { url: { type: 'string', description: 'Figma file link (or file key)' }, nodeIds: { type: 'array', items: { type: 'string' }, description: 'Layer ids from get_frame' }, scale: { type: 'number', description: '1-4, default 2' } }, required: ['url', 'nodeIds'] } },
];

// Runs a Figma tool. Returns { text, images, quiet } — quiet images are saved but not shown to the model.
export async function runFigmaTool(api, name, args = {}) {
  if (name === 'list_frames') {
    const { fileKey } = target(args);
    const file = await api.get(`/files/${fileKey}?depth=2`);
    const pages = (file.document?.children || []).map(page => ({ page: page.name, id: page.id,
      frames: (page.children || []).filter(n => ['FRAME', 'COMPONENT', 'COMPONENT_SET', 'SECTION'].includes(n.type)).slice(0, 80).map(n => ({ id: n.id, name: n.name, type: n.type })) }));
    return { text: JSON.stringify({ file: file.name, pages }), images: [] };
  }
  if (name === 'get_frame') {
    const { fileKey, nodeId } = target(args);
    check(nodeId, 'This link has no node-id: right-click the frame in Figma > Copy link to selection, or use list_frames');
    const result = await api.get(`/files/${fileKey}/nodes?ids=${encodeURIComponent(nodeId)}`);
    const node = result.nodes?.[nodeId]?.document; check(node, `Frame ${nodeId} not found in this file`);
    const { tree, truncated } = simplify(node);
    const box = node.absoluteBoundingBox || { width: 1280, height: 720 };
    const scale = Math.max(0.25, Math.min(2, 1600 / Math.max(box.width, box.height, 1)));
    const urls = await api.render(fileKey, [nodeId], Math.round(scale * 100) / 100);
    const images = urls[nodeId] ? [await api.download(urls[nodeId])] : [];
    return { text: JSON.stringify({ file: result.name, frame: node.name, size: [round(box.width), round(box.height)], truncated: truncated || undefined, tree }), images };
  }
  if (name === 'export_images') {
    const { fileKey } = target(args);
    const ids = (Array.isArray(args.nodeIds) ? args.nodeIds : []).map(id => String(id).replace(/-/g, ':')).slice(0, 10);
    check(ids.length, 'nodeIds required');
    const scale = Math.max(1, Math.min(4, Number(args.scale) || 2));
    const urls = await api.render(fileKey, ids, scale);
    const quiet = []; const missing = [];
    for (const id of ids) {
      if (!urls[id]) { missing.push(id); continue; }
      quiet.push({ node: id, image: await api.download(urls[id]) });
    }
    return { text: `Exported ${quiet.length} of ${ids.length}${missing.length ? ` (not rendered: ${missing.join(', ')})` : ''}.`, images: [], quiet };
  }
  throw new Error('Unknown Figma tool');
}

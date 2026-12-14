// permissions.mjs
// Izin per tool untuk agen AI bawaan: Izinkan (allow) / Tanya (ask) / Tolak (deny).
// Aturan disimpan per place (folder proyek) dan per chat ("Selalu di chat ini").
import fs from 'node:fs';
import path from 'node:path';
import { atomic, readJSON, check } from './store.mjs';

export const LEVELS = ['allow', 'ask', 'deny'];
export const MODES = ['direct', 'review', 'plan'];

// Tool milik ProNesiaCLI yang mengubah place atau menjalankan kode di Studio. Ini yang diberi gerbang izin.
export const GATED_OWN = ['run_luau', 'propose_change', 'ui_install', 'anim_build', 'anim_nesia', 'manage_hosted_plugin', 'run_custom_plugin'];
// Tool yang hanya menulis data proyek di PC (flow, catatan, skill, perintah tersimpan). Tidak ditanya, tapi tidak dipakai di mode Plan.
const NOTE_OWN = ['draw_flow', 'save_checkpoint', 'remember_work', 'save_skill', 'save_custom_plugin'];
// Tool Roblox Studio MCP yang hanya membaca. Tool Roblox lain (execute_luau, multi_edit, insert_asset, generate_*) dianggap mengubah place.
export const ROBLOX_READ = ['script_read', 'search_game_tree', 'screen_capture', 'get_console_output', 'skill', 'list_roblox_studios', 'get_studio_mode'];
// Menjalankan/menghentikan playtest tidak mengubah place, jadi tidak ditanya; tapi bukan bagian dari mode Plan yang hanya membaca.
const ROBLOX_ACTION = ['start_stop_play'];
// Tool MCP pihak ketiga yang namanya jelas hanya membaca (Figma get_frame, list_frames, ...). Hanya dipakai untuk mode Plan.
const MCP_READ = /^(get|list|read|search|describe|find|fetch)_/i;

// 'read' = hanya membaca; 'action' = efek samping tanpa mengubah place (playtest); 'note' = menulis data proyek di PC;
// 'write' = mengubah place / menjalankan kode / layanan luar (diberi gerbang izin).
export function classify(name, meta = {}) {
  if (name.startsWith('roblox_')) {
    const original = meta.original || name.slice(7);
    if (ROBLOX_READ.includes(original) || meta.annotations?.readOnlyHint === true) return 'read';
    if (ROBLOX_ACTION.includes(original)) return 'action';
    return 'write';
  }
  if (name.startsWith('mcp_')) return MCP_READ.test(meta.original || '') ? 'readish' : 'write';
  if (GATED_OWN.includes(name)) return 'write';
  if (NOTE_OWN.includes(name)) return 'note';
  return 'read';
}
export function gated(name, meta) { return classify(name, meta) === 'write'; }
// Tool yang boleh ditawarkan di mode Plan (hanya membaca).
export function planAllowed(name, meta) { return ['read', 'readish'].includes(classify(name, meta)); }

// Tingkat bawaan bila tidak ada aturan: Direct menjalankan langsung seperti sebelumnya; Review menanyakan tool yang
// langsung mengubah place (propose_change tetap jalan karena memang menunggu persetujuan di tab Changes); Plan menolak.
export function defaultLevel(mode, name) {
  if (mode === 'plan') return 'deny';
  if (mode === 'review') return name === 'propose_change' ? 'allow' : 'ask';
  return 'allow';
}

export class Permissions {
  constructor(store) { this.store = store; }
  file(project) { return path.join(this.store.project(project), 'permissions.json'); }
  rules(project) {
    const raw = readJSON(this.file(project), { rules: {} }).rules || {};
    return Object.fromEntries(Object.entries(raw).filter(([name, level]) => validName(name) && LEVELS.includes(level)));
  }
  // rules: { toolName: 'allow'|'ask'|'deny' }; nilai '' / null menghapus aturan (kembali ke bawaan mode).
  save(project, rules) {
    // Luau encodes an empty table as [], so an empty list means "no rules".
    if (Array.isArray(rules) && rules.length === 0) rules = {};
    check(rules && typeof rules === 'object' && !Array.isArray(rules), 'Rules must be an object');
    const entries = Object.entries(rules);
    check(entries.length <= 200, 'Too many rules');
    const clean = {};
    for (const [name, level] of entries) {
      check(validName(name), `Invalid tool name: ${name}`);
      if (level === '' || level === null || level === 'default') continue;
      check(LEVELS.includes(level), 'Level must be allow, ask or deny');
      clean[name] = level;
    }
    fs.mkdirSync(path.dirname(this.file(project)), { recursive: true });
    atomic(this.file(project), JSON.stringify({ rules: clean }, null, 2));
    return { rules: clean };
  }
  // Keputusan akhir untuk satu panggilan tool. Urutan: mode Plan (selalu tolak tulis) > aturan place 'deny' >
  // izin chat ("Selalu di chat ini") > aturan place > bawaan mode.
  level(project, mode, name, meta, chat) {
    if (!gated(name, meta)) return mode === 'plan' && !planAllowed(name, meta) ? 'deny' : 'allow';
    if (mode === 'plan') return 'deny';
    const rule = this.rules(project)[name];
    if (rule === 'deny') return 'deny';
    if (chat?.permissions?.[name] === 'allow') return 'allow';
    return rule || defaultLevel(mode, name);
  }
}
function validName(name) { return typeof name === 'string' && /^[\w.-]{1,80}$/.test(name); }

// Ringkasan aman untuk kartu persetujuan: kode Luau ditampilkan apa adanya (dipotong), sisanya JSON singkat.
export function preview(name, args = {}) {
  const cap = (value, max) => value.length > max ? `${value.slice(0, max)}\n…(${value.length - max} karakter lagi)` : value;
  if (typeof args.code === 'string') return { kind: 'luau', text: cap(args.code, 6000) };
  if (name === 'propose_change') {
    const target = Array.isArray(args.path) ? args.path.join('/') : Array.isArray(args.parent) ? [...args.parent, args.name].join('/') : args.docName || '';
    return { kind: 'change', text: cap(`${args.kind || 'change'}: ${target}\n${args.reason || ''}`, 2000) };
  }
  let json = '';
  try { json = JSON.stringify(args, null, 1); } catch { json = String(args); }
  return { kind: 'json', text: cap(json, 3000) };
}

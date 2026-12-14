// commands.mjs
// Perintah garis miring di tab AI: daftar perintah bawaan, prompt cepat sebagai perintah (/nama-prompt teks),
// dan pengisian placeholder {args}, {selection}, {script}. Prompt bisa global (semua place) atau milik project/place.
import { check } from './store.mjs';

// Perintah bawaan panel. `where` = siapa yang menjalankannya: 'panel' (plugin saja) atau 'bridge' (memanggil route).
export const BUILTIN_COMMANDS = [
  { name: 'new', hint: '', description: 'Mulai chat baru', where: 'panel' },
  { name: 'resume', hint: '[cari]', description: 'Buka chat sebelumnya (cari menurut judul atau teks)', where: 'bridge' },
  { name: 'rename', hint: '<judul>', description: 'Ganti nama chat ini', where: 'bridge' },
  { name: 'branch', hint: '', description: 'Salin chat ini ke chat baru dan lanjutkan di sana', where: 'bridge' },
  { name: 'export', hint: '[nama dokumen]', description: 'Simpan chat ini sebagai dokumen proyek (tab Docs)', where: 'bridge' },
  { name: 'model', hint: '[nama]', description: 'Pilih provider dan model', where: 'panel' },
  { name: 'mode', hint: 'langsung|tinjau|rencana', description: 'Pindah antara mode Langsung, Tinjau dan Rencana', where: 'panel' },
  { name: 'plan', hint: '[permintaan]', description: 'Pindah ke mode Rencana (dan kirim permintaannya, kalau ada)', where: 'panel' },
  { name: 'undo', hint: '', description: 'Batalkan jawaban AI terakhir di Studio', where: 'panel' },
  { name: 'init', hint: '[fokus]', description: 'Periksa place ini dan tulis aturannya ke document.md', where: 'bridge' },
  { name: 'rules', hint: '', description: 'Edit aturan global dan folder Rojo place ini', where: 'panel' },
  { name: 'agents', hint: '', description: 'Lihat, aktifkan/matikan dan tulis sub-agen (Settings)', where: 'panel' },
  { name: 'compact', hint: '[yang dipertahankan]', description: 'Ringkas pesan lama untuk mengosongkan konteks', where: 'bridge' },
  { name: 'stats', hint: '', description: 'Total token dan pemakaian konteks chat ini', where: 'bridge' },
  { name: 'skills', hint: '', description: 'Pilih skill untuk disebut, atau buka tab Skills', where: 'panel' },
  { name: 'mcp', hint: '', description: 'Buka tab Connectors (server MCP)', where: 'panel' },
  { name: 'memory', hint: '', description: 'Tampilkan dokumen proyek yang selalu aktif (disematkan di Docs)', where: 'panel' },
  { name: 'prompts', hint: '', description: 'Edit prompt cepat dan /perintah-nya', where: 'panel' },
  { name: 'queue', hint: '', description: 'Tampilkan atau hapus pesan yang menunggu dikirim', where: 'panel' },
  { name: 'clear', hint: '', description: 'Kosongkan kotak pesan', where: 'panel' },
  { name: 'help', hint: '', description: 'Daftar semua perintah', where: 'panel' },
];
const RESERVED = new Set(BUILTIN_COMMANDS.map(c => c.name));
export const MAX_PROMPTS = 40;
export const PLACEHOLDERS = ['{args}', '{selection}', '{script}'];

// "Cari & perbaiki bug" → "cari-perbaiki-bug". Only a-z, 0-9 and "-", at most 32 characters.
export function commandName(value) {
  return String(value || '').normalize('NFKD').replace(/[̀-ͯ]/g, '').toLowerCase()
    .replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 32).replace(/-+$/, '');
}
// Cleans a prompt list from the panel: label + text required, command derived from the label when empty,
// unique per list, never one of the built-in names (a numbered name is used instead).
export function normalizePrompts(list) {
  check(Array.isArray(list), 'Prompts must be a list');
  const out = []; const taken = new Set();
  for (const item of list.slice(0, MAX_PROMPTS)) {
    const label = String(item?.label || '').trim().slice(0, 60);
    const body = String(item?.text || '').trim().slice(0, 4000);
    if (!label || !body) continue;
    let base = commandName(item.command) || commandName(label) || 'prompt';
    if (RESERVED.has(base)) base = `${base}-prompt`.slice(0, 32);
    let command = base;
    for (let n = 2; taken.has(command); n++) command = `${base.slice(0, 29)}-${n}`;
    taken.add(command);
    out.push({ label, text: body, command });
  }
  return out;
}
// Project prompts win over global ones with the same command.
export function mergeCommands(globalPrompts, projectPrompts) {
  const rows = new Map();
  for (const p of normalizePrompts(globalPrompts || [])) rows.set(p.command, { ...p, scope: 'global' });
  for (const p of normalizePrompts(projectPrompts || [])) rows.set(p.command, { ...p, scope: 'project' });
  return [...rows.values()];
}
// "/nama  sisa teks" → { name: 'nama', args: 'sisa teks' }; anything else → null. A line starting with "//" is text.
export function parseSlash(input) {
  const value = String(input || '');
  const match = /^\/([A-Za-z0-9][\w-]{0,40})(?:[ \t]+([\s\S]*))?$/.exec(value.trimStart());
  if (!match || value.trimStart().startsWith('//')) return null;
  return { name: match[1].toLowerCase(), args: (match[2] || '').trim() };
}
// Fills {args}, {selection} and {script}. When the template has no {args} the arguments are added on a new line, so
// "/rapikan-script jangan ubah nama fungsi" still passes the extra wish.
export function expandPrompt(template, { args = '', selection = '', script = '' } = {}) {
  const extra = String(args || '').trim();
  const values = {
    args: extra,
    selection: String(selection || '').trim() || 'the selected instances (nothing is selected — ask which ones)',
    script: String(script || '').trim() || 'the script that is open in the editor (none is open — ask which one)',
  };
  let message = String(template).replace(/\{(args|selection|script)\}/g, (_, key) => values[key]);
  if (extra && !/\{args\}/.test(template)) message += `\n\n${extra}`;
  return message.replace(/[ \t]+\n/g, '\n').trim();
}
// Panel asks the bridge to expand "/nama teks"; unknown names return a helpful error with close matches.
export function expandCommand(commands, input, context = {}) {
  const parsed = parseSlash(input); check(parsed, 'Not a /command');
  const found = commands.find(c => c.command === parsed.name);
  if (!found) {
    const near = commands.map(c => c.command).filter(name => name.startsWith(parsed.name.slice(0, 2))).slice(0, 5);
    check(false, `Unknown command /${parsed.name}${near.length ? ` — did you mean ${near.map(n => '/' + n).join(', ')}?` : ' — type / to see the list'}`);
  }
  return { command: found.command, label: found.label, scope: found.scope, message: expandPrompt(found.text, { ...context, args: parsed.args }) };
}

// /init: the AI inspects the place and writes (or refreshes) the project rules in document.md, which is pinned by default and so
// always given to the AI and the CLIs. The repo's AGENTS.md (Rojo folder) is mentioned so the two do not contradict each other.
export function initPrompt({ focus = '', mode = 'review', repo = null, hasDocument = false } = {}) {
  const extra = String(focus || '').trim().slice(0, 2000);
  return [
    '/init: inspect this place and write its project rules.',
    '',
    '1. Inspect, read-only: project_tree for the top services, then the folders that hold game code (ServerScriptService, ReplicatedStorage, StarterPlayer, StarterGui, ServerStorage, Workspace models). Search the scripts (search_scripts, or roblox_script_grep / roblox_search_game_tree when those are offered) for RemoteEvent, DataStore, require and ModuleScript patterns. Read the 3-6 main scripts (read_script or roblox_script_read; entry points, shared modules) only as far as needed to see the style.',
    '2. Work out: the systems and where each lives, the client/server split and how they talk (remotes), data/saving, naming (PascalCase/camelCase, file and folder names), code style (type annotations, --!strict, module pattern, indentation, comments language), and any rule the code clearly follows.',
    `3. Write document.md with these sections, short and specific to this place (no generic advice): "# <place name>" then "## Architecture" (systems → path), "## Rules" (things every change must follow), "## Conventions" (naming and code style with a tiny example), "## Decisions" (keep any existing decisions). ${hasDocument ? 'document.md already has content: read_doc("document.md") first, keep what is still true and every user-written rule, and keep the "Recent applied changes" block exactly as it is.' : ''}`,
    repo?.content ? `4. The Rojo project's ${repo.file} is already given to you; do not copy it, only add what is specific to the place, and note any conflict for the user.` : '4. If the place is managed with Rojo, mention in the answer that the user can set the Rojo folder with /rules so its AGENTS.md is read too.',
    mode === 'plan'
      ? '5. Plan mode is on: do not write anything. Show the full proposed document.md in the plan; the user switches to Direct or Review to save it.'
      : `5. Save it with propose_change kind "update_document" (docName "document.md", expectedSource = the current content). ${mode === 'direct' ? 'In Direct mode it is saved immediately.' : 'In Review mode the user approves it in the Changes tab.'}`,
    '6. Answer in 2-4 lines: what you found (systems count, style) and that the rules are in document.md (pinned, always followed).',
    extra ? `\nFocus from the user: ${extra}` : '',
  ].join('\n').trim();
}


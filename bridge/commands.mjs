// commands.mjs
// Perintah garis miring di tab AI: daftar perintah bawaan, prompt cepat sebagai perintah (/nama-prompt teks),
// dan pengisian placeholder {args}, {selection}, {script}. Prompt bisa global (semua place) atau milik project/place.
import { check } from './store.mjs';

// Perintah bawaan panel. `where` = siapa yang menjalankannya: 'panel' (plugin saja) atau 'bridge' (memanggil route).
export const BUILTIN_COMMANDS = [
  { name: 'new', hint: '', description: 'Start a new chat', where: 'panel' },
  { name: 'resume', hint: '[search]', description: 'Open an earlier chat (search by title or text)', where: 'bridge' },
  { name: 'rename', hint: '<title>', description: 'Rename this chat', where: 'bridge' },
  { name: 'branch', hint: '', description: 'Copy this chat into a new one and continue there', where: 'bridge' },
  { name: 'export', hint: '[doc name]', description: 'Save this chat as a project document (Docs tab)', where: 'bridge' },
  { name: 'model', hint: '[name]', description: 'Choose the provider and model', where: 'panel' },
  { name: 'mode', hint: 'direct|review|plan', description: 'Switch between Direct, Review and Plan', where: 'panel' },
  { name: 'plan', hint: '[request]', description: 'Switch to Plan mode (and send the request, if given)', where: 'panel' },
  { name: 'undo', hint: '', description: 'Undo the last AI answer in Studio', where: 'panel' },
  { name: 'compact', hint: '[what to keep]', description: 'Summarise older messages to free up context', where: 'bridge' },
  { name: 'stats', hint: '', description: 'Token totals and context use of this chat', where: 'bridge' },
  { name: 'skills', hint: '', description: 'Pick a skill to mention, or open the Skills tab', where: 'panel' },
  { name: 'mcp', hint: '', description: 'Open the Connectors tab (MCP servers)', where: 'panel' },
  { name: 'memory', hint: '', description: 'Show the always-on project docs (pinned in Docs)', where: 'panel' },
  { name: 'prompts', hint: '', description: 'Edit quick prompts and their /commands', where: 'panel' },
  { name: 'queue', hint: '', description: 'Show or clear messages waiting to be sent', where: 'panel' },
  { name: 'clear', hint: '', description: 'Clear the message box', where: 'panel' },
  { name: 'help', hint: '', description: 'List every command', where: 'panel' },
];
const RESERVED = new Set([...BUILTIN_COMMANDS.map(c => c.name), 'init']);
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

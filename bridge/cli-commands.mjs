// cli-commands.mjs
// Kotak chat Terminal: daftar perintah "/" tiap CLI (bisa diubah pengguna, karena CLI sering menambah perintah),
// deteksi CLI yang sedang berjalan dari isi layar, riwayat prompt per place, dan cara mengirim teks multi-baris
// (bracketed paste lalu Enter terpisah) supaya satu pesan tidak terkirim per baris.
import { check } from './store.mjs';

// Defaults as documented by each CLI at the time of writing. The panel lets the user edit the list per CLI.
export const DEFAULT_CLI_COMMANDS = {
  claude: [
    ['/help', 'Show help and all commands'], ['/clear', 'Clear the conversation'], ['/compact', 'Summarise the conversation to free context'],
    ['/context', 'Show context use'], ['/cost', 'Token use and cost of this session'], ['/model', 'Choose the model'],
    ['/init', 'Write CLAUDE.md for this project'], ['/memory', 'Edit memory files'], ['/mcp', 'MCP servers and their tools'],
    ['/agents', 'Manage sub-agents'], ['/permissions', 'Tool permissions'], ['/resume', 'Resume an earlier conversation'],
    ['/review', 'Review changes'], ['/status', 'Version, model, account'], ['/config', 'Settings'], ['/doctor', 'Check the installation'],
    ['/export', 'Export the conversation'], ['/exit', 'Quit'],
  ],
  codex: [
    ['/model', 'Choose model and reasoning effort'], ['/approvals', 'What Codex may do without asking'], ['/new', 'Start a new conversation'],
    ['/init', 'Write AGENTS.md for this project'], ['/compact', 'Summarise the conversation to free context'], ['/review', 'Review changes'],
    ['/diff', 'Show the git diff'], ['/mention', 'Mention a file'], ['/status', 'Session settings and token use'], ['/mcp', 'MCP tools'],
    ['/undo', 'Undo the last turn'], ['/logout', 'Sign out'], ['/quit', 'Quit'],
  ],
  gemini: [
    ['/help', 'Show help'], ['/clear', 'Clear the screen and context'], ['/compress', 'Summarise the conversation to free context'],
    ['/chat save', 'Save the conversation'], ['/chat resume', 'Resume a saved conversation'], ['/chat list', 'List saved conversations'],
    ['/memory show', 'Show loaded GEMINI.md memory'], ['/memory add', 'Add to memory'], ['/memory refresh', 'Reload memory files'],
    ['/init', 'Write GEMINI.md for this project'], ['/mcp', 'MCP servers and tools'], ['/tools', 'Available tools'], ['/stats', 'Token use of this session'],
    ['/restore', 'Restore files from a checkpoint'], ['/settings', 'Settings'], ['/about', 'Version'], ['/quit', 'Quit'],
  ],
  devin: [['/help', 'Show help and all commands'], ['/clear', 'Clear the conversation'], ['/model', 'Choose the model'], ['/exit', 'Quit']],
  shell: [],
};
export const CLI_LABELS = { claude: 'Claude Code', codex: 'Codex', gemini: 'Gemini CLI', devin: 'Devin CLI', shell: 'Shell' };
export const CLI_IDS = Object.keys(DEFAULT_CLI_COMMANDS);

const asRows = list => list.map(([command, description]) => ({ command, description }));
export function cliCommands(config = {}) {
  const saved = config.terminalCommands || {};
  const out = {};
  for (const cli of CLI_IDS) out[cli] = Array.isArray(saved[cli]) ? saved[cli] : asRows(DEFAULT_CLI_COMMANDS[cli]);
  return out;
}
// Lines "/cmd  description" (or rows) → clean rows. An empty list resets the CLI to the defaults.
export function cleanCliCommands(list) {
  check(Array.isArray(list) && list.length <= 80, 'Up to 80 commands per CLI');
  const out = []; const seen = new Set();
  for (const row of list) {
    const command = String(row?.command || '').trim().replace(/\s+/g, ' ').slice(0, 60);
    if (!/^\/[A-Za-z0-9][\w:-]*( [\w:-]+)?$/.test(command) || seen.has(command)) continue;
    seen.add(command);
    out.push({ command, description: String(row?.description || '').replace(/\s+/g, ' ').trim().slice(0, 120) });
  }
  return out;
}

// Which CLI is on screen: each one prints its name in its banner or footer. Only the end of the screen is checked,
// so an exited CLI further up does not count once the shell prompt is back.
const SIGNS = [
  ['claude', /Claude Code|\? for shortcuts|claude\.ai\/code|Welcome to Claude/i],
  ['codex', /OpenAI Codex|codex>|>_ OpenAI|Codex CLI/i],
  ['gemini', /Gemini CLI|gemini-2|gemini-3|Tips for getting started.*GEMINI\.md|\bGEMINI\.md\b/i],
  ['devin', /Devin CLI|devin>|Devin for Terminal/i],
];
export function detectCli(screenText, alternate = false) {
  const tail = String(screenText || '').slice(-6000);
  const lines = tail.split('\n'); const bottom = lines.slice(-4).join('\n');
  // A shell prompt on the last lines means no CLI is running (PowerShell "PS C:\…>" or CMD "C:\…>").
  if (!alternate && /(^|\n)\s*(PS )?[A-Za-z]:\\[^\n]*>\s*$/.test(bottom.trimEnd() + ' ')) return 'shell';
  let best = 'shell'; let at = -1;
  for (const [id, pattern] of SIGNS) {
    const all = [...tail.matchAll(new RegExp(pattern.source, 'gi'))];
    const last = all.length ? all.at(-1).index : -1;
    if (last > at) { at = last; best = id; }
  }
  return best;
}

// Text for the CLI: wrapped in bracketed-paste markers when the program asked for them (so new lines stay inside one
// message), otherwise new lines become carriage returns. Enter is sent separately afterwards.
export function pasteSequence(value, bracketed) {
  const clean = String(value).replace(/\r\n?/g, '\n').replace(/\x1b/g, '');
  if (bracketed) return `\x1b[200~${clean}\x1b[201~`;
  return clean.replace(/\n/g, '\r');
}

// Prompt history per place (newest last); sending the same text again moves it to the end instead of repeating it.
export const MAX_PROMPT_HISTORY = 100;
export function pushHistory(list, value) {
  const entry = String(value).trim().slice(0, 8000);
  const rows = Array.isArray(list) ? list.filter(item => typeof item === 'string' && item !== entry) : [];
  if (entry) rows.push(entry);
  return rows.slice(-MAX_PROMPT_HISTORY);
}

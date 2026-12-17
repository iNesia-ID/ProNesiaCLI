// ask.mjs
// `pronesia ask` and `pronesia places`: talk to the running bridge from a Windows terminal (or a script) without the panel.
// Pure Node.js, no PowerShell: works in cmd, PowerShell, Windows Terminal and in the Studio terminal of ProNesiaCLI.
import fs from 'node:fs';
import path from 'node:path';

const ASK_USAGE = 'Usage: pronesia ask "<task>" [--place <name>] [--json] [--allow <tool,...>] [--allow-writes] [--mode direct|review|plan] [--provider <id>] [--model <name>]';

export function parseAskArgs(args) {
  const options = { words: [], allow: [], allowWrites: false, json: false };
  const value = (i, flag) => {
    const next = args[i + 1];
    if (next === undefined || next.startsWith('--')) throw new Error(`${flag} needs a value\n${ASK_USAGE}`);
    return next;
  };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === '--json') options.json = true;
    else if (arg === '--allow-writes') options.allowWrites = true;
    else if (arg === '--place') options.place = value(i++, arg);
    else if (arg === '--allow') options.allow.push(...value(i++, arg).split(',').map(s => s.trim()).filter(Boolean));
    else if (arg === '--mode') {
      options.mode = value(i++, arg);
      if (!['direct', 'review', 'plan'].includes(options.mode)) throw new Error(`--mode must be direct, review or plan\n${ASK_USAGE}`);
    }
    else if (arg === '--provider') options.provider = value(i++, arg);
    else if (arg === '--model') options.model = value(i++, arg);
    else if (arg === '--') options.words.push(...args.slice(i + 1)), i = args.length;
    else if (arg.startsWith('--')) throw new Error(`Invalid option: ${arg}\n${ASK_USAGE}`);
    else options.words.push(arg);
  }
  for (const name of options.allow) if (!/^[\w.-]{1,80}$/.test(name)) throw new Error(`Invalid tool name for --allow: ${name}`);
  options.message = options.words.join(' ').trim();
  return options;
}

export function bridgeUrl(env = process.env) {
  return (env.PRONESIA_BRIDGE_URL || `http://127.0.0.1:${env.PRONESIA_PORT || 38471}`).replace(/\/+$/, '');
}
// The connection token: PRONESIA_TOKEN, else the token file in the data folder the bridge reports on /health.
export async function connectionToken(url, env = process.env, fetchImpl = fetch) {
  if (env.PRONESIA_TOKEN) return env.PRONESIA_TOKEN.trim();
  const folders = [];
  try {
    const health = await (await fetchImpl(`${url}/health`)).json();
    if (health?.name === 'ProNesiaCLI' && typeof health.data === 'string') folders.push(health.data);
  } catch (error) {
    throw new Error(`The ProNesiaCLI bridge is not running at ${url} (${error.cause?.code || error.message}). Start it with: pronesia start`);
  }
  if (env.PRONESIA_DATA) folders.push(env.PRONESIA_DATA);
  if (env.LOCALAPPDATA) folders.push(path.join(env.LOCALAPPDATA, 'ProNesiaCLI', '.pronesia'));
  for (const folder of folders) {
    try { const token = fs.readFileSync(path.join(folder, 'connection-token.txt'), 'utf8').trim(); if (token) return token; } catch { /* next */ }
  }
  throw new Error('Could not read the connection token. Set PRONESIA_TOKEN to the token from connection-token.txt.');
}
export async function post(url, token, route, body, fetchImpl) {
  let response;
  try {
    response = await fetchImpl(`${url}${route}`, { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` }, body: JSON.stringify(body) });
  } catch (error) { throw new Error(`Lost the connection to the bridge (${error.cause?.code || error.message}).`); }
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || `Bridge answered ${response.status}`);
  return data;
}
async function readStdin(stdin) {
  if (!stdin || stdin.isTTY) return '';
  let data = '';
  for await (const chunk of stdin) { data += chunk; if (data.length > 60000) break; }
  return data.trim();
}

// io: { stdout, stderr, stdin, env, fetch } so tests can run it in-process.
export async function runAsk(args, io = {}) {
  const out = io.stdout || process.stdout; const err = io.stderr || process.stderr; const env = io.env || process.env; const fetchImpl = io.fetch || fetch;
  let options;
  try { options = parseAskArgs(args); } catch (error) { err.write(`${error.message}\n`); return 1; }
  if (!options.message) options.message = await readStdin(io.stdin === undefined ? process.stdin : io.stdin);
  if (!options.message) { err.write(`Give the task in quotes.\n${ASK_USAGE}\n`); return 1; }
  const url = bridgeUrl(env);
  const result = { ok: false, place: null, chatId: null, runId: null, status: 'failed', answer: '', tools: [], notices: [], usage: null, error: null };
  const finish = code => { if (options.json) out.write(`${JSON.stringify(result)}\n`); return code; };
  let token; let started;
  try {
    token = await connectionToken(url, env, fetchImpl);
    started = await post(url, token, '/ai/ask', { place: options.place, message: options.message, allow: options.allow, allowWrites: options.allowWrites,
      mode: options.mode, provider: options.provider, model: options.model }, fetchImpl);
  } catch (error) { result.error = error.message; if (!options.json) err.write(`${error.message}\n`); return finish(1); }
  Object.assign(result, { place: started.place, chatId: started.chatId, runId: started.runId, status: 'running' });
  if (!options.json) err.write(`[${started.place} · ${started.provider}/${started.model} · ${started.mode}]\n`);
  // Ctrl+C stops the answer in the bridge too.
  let interrupted = false;
  const onSigint = () => { interrupted = true; void post(url, token, '/ai/ask/cancel', { runId: started.runId }, fetchImpl).catch(() => {}); };
  if (!io.stdout) process.once('SIGINT', onSigint);
  let after = 0; let ended = false; let lastText = '';
  const tools = new Map();
  try {
    while (!ended) {
      const poll = await post(url, token, '/ai/ask/poll', { runId: started.runId, after, wait: 20000 }, fetchImpl);
      for (const event of poll.events) {
        after = Math.max(after, event.seq);
        if (event.kind === 'text') {
          result.answer += event.text; lastText += event.text;
          if (!options.json) out.write(event.text);
        } else if (event.kind === 'tool') {
          // A new step after tools: the answer shown at the end is the text of the last step.
          if (event.status === 'running' && lastText) { lastText = ''; if (!options.json) out.write('\n'); }
          const row = tools.get(event.id) || { name: event.name, status: event.status, summary: '' };
          row.status = event.status; if (event.summary) row.summary = event.summary; if (event.error) row.error = String(event.error).slice(0, 500);
          tools.set(event.id, row);
          if (!options.json && ['done', 'error'].includes(event.status)) err.write(`  ${event.status === 'error' ? '✗' : '✓'} ${event.name}${row.summary ? `: ${row.summary}` : ''}\n`);
        } else if (event.kind === 'notice') {
          result.notices.push(event.text); if (!options.json) err.write(`  ! ${event.text}\n`);
        } else if (event.kind === 'done') {
          ended = true; result.usage = event.usage || null; result.status = event.cancelled ? 'cancelled' : 'completed';
        } else if (event.kind === 'error') {
          ended = true; result.status = 'failed'; result.error = event.text;
        }
      }
      if (!ended && poll.status !== 'running' && poll.seq <= after) { ended = true; result.status = poll.status; }
    }
  } catch (error) { result.error = error.message; result.status = 'failed'; }
  finally { if (!io.stdout) process.off('SIGINT', onSigint); }
  result.tools = [...tools.values()];
  result.answer = (lastText || result.answer).trim();
  result.ok = result.status === 'completed';
  if (!options.json) {
    out.write('\n');
    if (result.error) err.write(`Error: ${result.error}\n`);
    else if (interrupted || result.status === 'cancelled') err.write('Stopped.\n');
  }
  return finish(result.ok ? 0 : 1);
}

export async function runPlaces(args, io = {}) {
  const out = io.stdout || process.stdout; const err = io.stderr || process.stderr; const env = io.env || process.env; const fetchImpl = io.fetch || fetch;
  const json = args.includes('--json');
  if (args.some(a => a !== '--json')) { err.write('Usage: pronesia places [--json]\n'); return 1; }
  try {
    const url = bridgeUrl(env);
    const { places } = await post(url, await connectionToken(url, env, fetchImpl), '/places', {}, fetchImpl);
    if (json) out.write(`${JSON.stringify(places)}\n`);
    else out.write(places.length ? places.map(p => `${p.name}  (${p.project})`).join('\n') + '\n' : 'No place is connected. Open a place in Roblox Studio with the ProNesiaCLI plugin.\n');
    return 0;
  } catch (error) { err.write(`${error.message}\n`); return 1; }
}

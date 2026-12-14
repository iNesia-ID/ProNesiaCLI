// Tahap 3 roadmap: /init dan aturan global (+ AGENTS.md repo Rojo), hooks per place, dan `pronesia ask` tanpa panel.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { App } from '../bridge/server.mjs';
import { findProvider } from '../bridge/providers.mjs';
import { projectMemory } from '../bridge/memory.mjs';
import { contextText } from '../bridge/terminal.mjs';
import { BUILTIN_COMMANDS, initPrompt, normalizePrompts } from '../bridge/commands.mjs';
import { cleanHook, toolPattern, luauLongString, targetPath, hookNotes, MAX_HOOKS } from '../bridge/hooks.mjs';
import { parseAskArgs, runAsk, runPlaces } from '../bin/ask.mjs';

const project = 'place_1';
const cli = fileURLToPath(new URL('../bin/pronesia.mjs', import.meta.url));
function tempRoot(t, name) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `pronesia-${name}-`));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}
const sse = turn => new Response(`data: ${JSON.stringify(turn)}\n\ndata: [DONE]\n\n`);
const toolTurn = (id, name, args) => ({ choices: [{ delta: { tool_calls: [{ index: 0, id, function: { name, arguments: JSON.stringify(args) } }] }, finish_reason: 'tool_calls' }] });
const textTurn = content => ({ choices: [{ delta: { content }, finish_reason: 'stop' }] });
function fakeStudio(calls) {
  return {
    listTools: async () => [{ name: 'execute_luau' }, { name: 'script_read' }],
    studioId: async () => 'studio-id',
    callRich: async (name, args) => { calls.push({ name, args }); return { text: `ran ${name}`, images: [] }; },
    available: () => true, stop: () => {},
  };
}
function bridgeWith(root, turns, calls, seen = []) {
  return new App(root, { ai: { studio: fakeStudio(calls), fetch: async (_, request) => {
    seen.push(JSON.parse(request.body));
    const next = turns.shift(); assert.ok(next, 'model asked for more turns than the test planned');
    return sse(next);
  } } });
}
function newRun(id = 'run') { return { id, chatId: 'chat', project, session: 'studio', status: 'running', abort: new AbortController(), seq: 0, events: [] }; }
const auth = bridge => ({ headers: { authorization: `Bearer ${bridge.store.token}` } });
// Panel routes need a connected Studio window.
const route = (bridge, pathname, body) => { if (!bridge.sessions.has(project)) bridge.connect(project, body.session, 'Place'); return bridge.route(auth(bridge), body, { pathname }); };
// A PC command that behaves the same on Windows (cmd.exe) and Linux (sh): node -e with a script file.
function nodeCommand(dir, name, source) {
  const file = path.join(dir, name); fs.writeFileSync(file, source);
  return `"${process.execPath}" "${file}"`;
}

test('global rules and the Rojo AGENTS.md reach the AI tab prompt and the CLI context files, place rules last', t => {
  const root = tempRoot(t, 'rules');
  const repo = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-repo-')); t.after(() => fs.rmSync(repo, { recursive: true, force: true }));
  fs.writeFileSync(path.join(repo, 'AGENTS.md'), '# Repo rules\n- Use --!strict in every module.\n');
  const bridge = new App(root);
  bridge.store.saveDocument(project, '# Kampung\n\n## Rules\n- Server owns coins.\n');
  return (async () => {
    const empty = await route(bridge, '/ai/rules', { project, session: 's' });
    assert.equal(empty.global, ''); assert.equal(empty.rojoFolder, ''); assert.equal(empty.agents, null);
    await assert.rejects(route(bridge, '/ai/rules/save', { project, session: 's', rojoFolder: 'relative/folder' }), /full path/);
    await assert.rejects(route(bridge, '/ai/rules/save', { project, session: 's', rojoFolder: path.join(repo, 'missing') }), /Folder not found/);
    await assert.rejects(route(bridge, '/ai/rules/save', { project, session: 's', rojoFolder: bridge.store.project(project) }), /not a ProNesiaCLI data folder/);
    const saved = await route(bridge, '/ai/rules/save', { project, session: 's', global: 'Balas dalam bahasa Indonesia.\r\n', rojoFolder: `"${repo}"` });
    assert.equal(saved.global, 'Balas dalam bahasa Indonesia.');
    assert.equal(saved.rojoFolder, path.resolve(repo));
    assert.deepEqual(saved.agents, { found: true, file: 'AGENTS.md', size: fs.statSync(path.join(repo, 'AGENTS.md')).size });
    assert.equal(fs.readFileSync(path.join(root, 'global-rules.md'), 'utf8'), 'Balas dalam bahasa Indonesia.\n');
    // The Rojo folder is local: never part of what is copied into the map.
    const memory = projectMemory(bridge, project);
    assert.equal(memory.global, 'Balas dalam bahasa Indonesia.');
    assert.match(memory.repo.content, /--!strict/);
    const system = bridge.ai.system(project, 'direct', false);
    const at = text => system.indexOf(text);
    assert.ok(at("User's global rules") > 0 && at('AGENTS.md from this place\'s Rojo project') > at("User's global rules") && at('Project rules from document.md') > at('AGENTS.md from'), 'order: global, repo, place');
    const context = contextText(false, null, [], false, memory);
    assert.match(context, /## Your global rules[\s\S]*Balas dalam bahasa Indonesia[\s\S]*## AGENTS\.md from the Rojo project[\s\S]*## Rules from document\.md/);
    // Clearing both removes them again.
    const cleared = await route(bridge, '/ai/rules/save', { project, session: 's', global: '  ', rojoFolder: '' });
    assert.equal(cleared.global, ''); assert.equal(cleared.agents, null);
    assert.equal(fs.existsSync(path.join(root, 'global-rules.md')), false);
    assert.doesNotMatch(bridge.ai.system(project, 'direct', false), /global rules|Rojo project/);
  })();
});

test('/init is a built-in command that expands to an inspect-and-write prompt fitting the mode', async t => {
  const root = tempRoot(t, 'init');
  const bridge = new App(root);
  assert.ok(BUILTIN_COMMANDS.some(c => c.name === 'init' && c.where === 'bridge'));
  assert.ok(BUILTIN_COMMANDS.some(c => c.name === 'rules' && c.where === 'panel'));
  // A quick prompt can never take the name of a built-in command.
  assert.deepEqual(normalizePrompts([{ label: 'init', text: 'x' }, { label: 'rules', text: 'y' }]).map(p => p.command), ['init-prompt', 'rules-prompt']);
  const fresh = await route(bridge, '/ai/command/expand', { project, session: 's', text: '/init fokus ke sistem toko' });
  assert.equal(fresh.command, 'init');
  assert.match(fresh.message, /project_tree/);
  assert.match(fresh.message, /update_document/);
  assert.match(fresh.message, /Focus from the user: fokus ke sistem toko/);
  assert.match(fresh.message, /set the Rojo folder with \/rules/);
  assert.doesNotMatch(fresh.message, /already has content/);
  bridge.store.saveDocument(project, '# Kampung\n\n## Rules\n- Server owns coins.\n');
  bridge.ai.setMode('plan');
  const plan = await route(bridge, '/ai/command/expand', { project, session: 's', text: '/init' });
  assert.match(plan.message, /already has content/);
  assert.match(plan.message, /Plan mode is on: do not write anything/);
  assert.match(initPrompt({ mode: 'direct', repo: { file: 'AGENTS.md', content: 'x' } }), /AGENTS\.md is already given to you[\s\S]*saved immediately/);
});

test('hooks are validated, matched by tool pattern and stored locally (not in the map copy)', async t => {
  const root = tempRoot(t, 'hooks-store');
  const bridge = new App(root);
  assert.throws(() => cleanHook({ name: 'x', event: 'sometimes', action: 'luau', code: 'print(1)' }), /event must be/);
  assert.throws(() => cleanHook({ event: 'before_tool', action: 'shell', command: 'x' }), /action must be/);
  assert.throws(() => cleanHook({ event: 'before_tool', action: 'luau', code: '  ' }), /Luau code required/);
  assert.throws(() => cleanHook({ event: 'after_change', action: 'command', command: 'a\nb' }), /one command line/);
  assert.throws(() => cleanHook({ event: 'after_change', action: 'command', command: 'x', timeout: 500 }), /1-120 seconds/);
  assert.throws(() => cleanHook({ event: 'after_change', action: 'command', command: 'x', tools: 'run_luau; rm' }), /tool names/);
  const hook = cleanHook({ event: 'after_change', action: 'command', command: '  selene .  ', tools: 'run_luau, roblox_*' });
  assert.equal(hook.command, 'selene .'); assert.equal(hook.timeout, 30); assert.equal(hook.enabled, true); assert.equal(hook.name, 'Hook 1');
  const match = toolPattern('run_luau, roblox_*');
  assert.equal(match('roblox_multi_edit'), true); assert.equal(match('RUN_LUAU'), true); assert.equal(match('read_script'), false);
  // Empty pattern: only tools that change the place. "*": every tool.
  assert.equal(toolPattern('')('read_script', false), false);
  assert.equal(toolPattern('')('run_luau', true), true);
  assert.equal(toolPattern('*')('read_script', false), true);
  assert.equal(luauLongString('a]]b'), '[=[a]]b]=]');
  assert.equal(luauLongString('x]=]y]]'), '[==[x]=]y]]]==]');
  assert.equal(targetPath({ path: ['ServerStorage', 'Secret'] }), 'ServerStorage/Secret');
  assert.equal(targetPath({ parent: ['Workspace'], name: 'Door' }), 'Workspace/Door');
  assert.equal(hookNotes([{ hook: 'a', ok: true, text: '' }, { hook: 'b', ok: false, text: 'boom' }]), '[hook b, failed] boom');
  const saved = await route(bridge, '/hooks/save', { project, session: 's', hooks: [hook, { ...hook, name: 'Copy' }] });
  assert.equal(saved.hooks.length, 2);
  assert.notEqual(saved.hooks[0].id, saved.hooks[1].id, 'duplicate ids are replaced');
  assert.equal((await route(bridge, '/hooks/list', { project, session: 's' })).hooks.length, 2);
  assert.deepEqual((await route(bridge, '/hooks/save', { project, session: 's', hooks: {} })).hooks, []);
  await assert.rejects(route(bridge, '/hooks/save', { project, session: 's', hooks: Array.from({ length: MAX_HOOKS + 1 }, () => hook) }), /Up to 30 hooks/);
  // Never part of what the plugin copies into the map.
  const exported = JSON.stringify((await import('../bridge/memory.mjs')).exportMemory(bridge, project));
  assert.doesNotMatch(exported, /selene/);
  assert.ok(fs.existsSync(path.join(bridge.store.project(project), 'hooks.json')));
});

test('a Luau hook in Studio blocks a tool before it runs; its feedback reaches the model', async t => {
  const root = tempRoot(t, 'hooks-luau');
  const calls = []; const luau = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'game.ServerStorage.Secret:Destroy()' }), textTurn('Blocked, so I stopped.')];
  const bridge = bridgeWith(root, turns, calls);
  bridge.connect(project, 'studio', 'Place');
  bridge.command = async (_project, _session, name, args) => {
    luau.push({ name, args });
    // The hook gets a `hook` table; this fake Studio answers like the real execute_luau would for `return false, "..."`.
    assert.equal(name, 'execute_luau'); assert.equal(args.noUndo, true);
    assert.match(args.code, /local hook = game:GetService\("HttpService"\):JSONDecode\(\[=*\[/);
    assert.match(args.code, /"tool":"roblox_execute_luau"/);
    return { output: 'checked', returned: 'false, Do not touch ServerStorage' };
  };
  bridge.hooks.save(project, [{ name: 'Lindungi ServerStorage', event: 'before_tool', action: 'luau', tools: 'roblox_execute_luau', code: 'if hook.args.code:find("ServerStorage") then return false, "Do not touch ServerStorage" end' }]);
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Clean up' }] };
  await bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  assert.equal(calls.length, 0, 'the blocked tool never ran');
  assert.equal(luau.length, 1);
  const tool = chat.messages.find(m => m.role === 'tool');
  assert.match(tool.content, /Blocked by a hook of this place: Do not touch ServerStorage/);
  assert.match(tool.content, /\[hook Lindungi ServerStorage\]/);
  assert.ok(run.events.some(e => e.kind === 'notice' && /Hook:/.test(e.text)));
  assert.equal(run.status, 'completed');
});

test('command hooks: exit 2 blocks, output after a change goes back to the model, answer_done shows a note', async t => {
  const root = tempRoot(t, 'hooks-cmd');
  const scripts = tempRoot(t, 'hooks-scripts');
  const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'print("ok")' }), toolTurn('c2', 'roblox_execute_luau', { code: 'error("BAD")' }), textTurn('All done.')];
  const bridge = bridgeWith(root, turns, calls);
  bridge.connect(project, 'studio', 'Place');
  const guard = nodeCommand(scripts, 'guard.mjs', `let s='';process.stdin.on('data',d=>s+=d).on('end',()=>{const h=JSON.parse(s);if(h.args.code.includes('BAD')){process.stderr.write('code contains BAD');process.exit(2)}process.exit(0)})`);
  const lint = nodeCommand(scripts, 'lint.mjs', `console.log('lint '+process.env.PRONESIA_HOOK_EVENT+' '+process.env.PRONESIA_HOOK_TOOL+' run-token:'+(process.env.PRONESIA_RUN_TOKEN||'none'))`);
  const done = nodeCommand(scripts, 'done.mjs', `let s='';process.stdin.on('data',d=>s+=d).on('end',()=>{console.log('answer was: '+JSON.parse(s).answer)})`);
  bridge.hooks.save(project, [
    { name: 'Guard', event: 'before_tool', action: 'command', command: guard },
    { name: 'Lint', event: 'after_change', action: 'command', command: lint, tools: 'roblox_*' },
    { name: 'Off', event: 'after_change', action: 'command', command: lint, enabled: false },
    { name: 'Done', event: 'answer_done', action: 'command', command: done },
  ]);
  const previous = process.env.PRONESIA_RUN_TOKEN; process.env.PRONESIA_RUN_TOKEN = 'secret-run-token';
  t.after(() => { if (previous === undefined) delete process.env.PRONESIA_RUN_TOKEN; else process.env.PRONESIA_RUN_TOKEN = previous; });
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  await bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  assert.equal(calls.length, 1, 'only the first call ran');
  const [first, second] = chat.messages.filter(m => m.role === 'tool');
  assert.match(first.content, /ran execute_luau[\s\S]*\[hook Lint\] lint after_change roblox_execute_luau run-token:none/);
  assert.equal((first.content.match(/\[hook Lint\]/g) || []).length, 1, 'a disabled hook does not run');
  assert.match(second.content, /Blocked by a hook of this place: code contains BAD/);
  assert.ok(run.events.some(e => e.kind === 'notice' && /answer was: All done\./.test(e.text)));
  // A hook that cannot start or times out is only a warning.
  bridge.hooks.save(project, [{ name: 'Slow', event: 'before_tool', action: 'command', timeout: 1, command: nodeCommand(scripts, 'slow.mjs', 'setTimeout(()=>{}, 5000)') }]);
  const slow = await bridge.hooks.run(project, 'before_tool', { tool: 'run_luau', args: {}, changing: true });
  assert.equal(slow.blocked, false); assert.match(slow.notes[0].text, /Timed out after 1 s/);
  // The Test button runs a hook that is not saved yet and never blocks anything.
  const tested = await route(bridge, '/hooks/test', { project, session: 'studio', hook: { event: 'before_tool', action: 'command', command: guard } });
  assert.equal(tested.ok, true); assert.equal(tested.blocks, false); assert.equal(tested.tool, 'run_luau');
});

test('hooks also apply to external CLIs over /rpc', async t => {
  const root = tempRoot(t, 'hooks-rpc');
  const scripts = tempRoot(t, 'hooks-rpc-scripts');
  const bridge = new App(root);
  bridge.tokens.set('tok', { id: 'cli', status: 'running', project, session: 's' });
  bridge.session = () => {};
  bridge.hooks.save(project, [{ name: 'No Luau', event: 'before_tool', action: 'command', tools: 'run_luau', command: nodeCommand(scripts, 'no.mjs', "process.stderr.write('not from a CLI');process.exit(2)") }]);
  const rpc = await bridge.route({ headers: { authorization: 'Bearer tok' } }, { method: 'tools/call', params: { name: 'run_luau', arguments: { code: 'x' } } }, { pathname: '/rpc' });
  assert.equal(rpc.isError, true);
  assert.match(rpc.content[0].text, /Blocked by a hook of this place: not from a CLI/);
});

test('pronesia ask: a headless answer refuses writes unless allowed, and runs end to end over HTTP', async t => {
  const root = tempRoot(t, 'ask');
  const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'Instance.new("Part").Parent = workspace' }), textTurn('I could not build it: run_luau needs --allow.'),
    toolTurn('c2', 'roblox_execute_luau', { code: 'print(1)' }), textTurn('Built.')];
  const bridge = bridgeWith(root, turns, calls);
  t.after(() => bridge.close());
  const url = await bridge.listen(0);
  const env = { PRONESIA_BRIDGE_URL: url, PRONESIA_TOKEN: bridge.store.token };
  const io = () => { const out = []; const err = []; return { out, err, stdout: { write: s => out.push(s) }, stderr: { write: s => err.push(s) }, stdin: null, env }; };
  // No place connected yet.
  let streams = io();
  assert.equal(await runAsk(['list', 'remotes'], streams), 1);
  assert.match(streams.err.join(''), /No place is connected/);
  bridge.connect(project, 'studio', 'Kampung Nelayan');
  bridge.connect('place_2', 'studio-2', 'Kampung Lain');
  bridge.ai.setProvider('9router', { apiKey: 'k' });
  bridge.ai.setDefaults('9router', 'model');
  streams = io();
  assert.equal(await runPlaces(['--json'], streams), 0);
  assert.deepEqual(JSON.parse(streams.out.join('')).map(p => p.name).sort(), ['Kampung Lain', 'Kampung Nelayan']);
  streams = io();
  assert.equal(await runAsk(['build a part'], streams), 1);
  assert.match(streams.err.join(''), /More than one place is connected/);
  streams = io();
  assert.equal(await runAsk(['build a part', '--place', 'kampung'], streams), 1);
  assert.match(streams.err.join(''), /matches more than one place/);
  // Default: the write is refused, the answer still completes (exit 0) and says so.
  streams = io();
  assert.equal(await runAsk(['build', 'a', 'part', '--place', 'Kampung Nelayan', '--json'], streams), 0);
  const refused = JSON.parse(streams.out.join(''));
  assert.equal(refused.ok, true); assert.equal(refused.place, 'Kampung Nelayan');
  assert.equal(refused.answer, 'I could not build it: run_luau needs --allow.');
  assert.equal(refused.tools[0].status, 'error');
  assert.match(refused.tools[0].error, /--allow roblox_execute_luau or --allow-writes/);
  assert.equal(calls.length, 0);
  const chat = bridge.ai.load(project, refused.chatId);
  assert.match(chat.title, /^\[ask\] build a part/);
  // --allow by tool name lets it run; text goes to stdout, tool lines to stderr.
  streams = io();
  assert.equal(await runAsk(['--place', 'nelayan', '--allow', 'roblox_execute_luau', 'build it'], streams), 0);
  assert.equal(calls.length, 1);
  assert.match(streams.out.join(''), /Built\./);
  assert.match(streams.err.join(''), /\[Kampung Nelayan · 9router\/model · direct\][\s\S]*✓ roblox_execute_luau/);
  // A place Deny rule still wins over --allow-writes.
  bridge.permissions.save(project, { roblox_execute_luau: 'deny' });
  const run = { id: 'h', chatId: 'chat', project, session: 'studio', status: 'running', abort: new AbortController(), seq: 0, events: [], headless: { allow: new Set(), allowWrites: true } };
  turns.push(toolTurn('c3', 'roblox_execute_luau', { code: 'print(2)' }), textTurn('denied'));
  const denyChat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  await bridge.ai.loop(run, denyChat, findProvider('9router'), 'model');
  assert.equal(calls.length, 1);
  assert.match(denyChat.messages.find(m => m.role === 'tool').content, /set to Deny/);
  // Argument errors never reach the bridge.
  assert.throws(() => parseAskArgs(['--mode', 'fast', 'x']), /--mode must be/);
  assert.throws(() => parseAskArgs(['--allow', 'a;b', 'x']), /Invalid tool name/);
  assert.throws(() => parseAskArgs(['--place']), /needs a value/);
  assert.deepEqual(parseAskArgs(['--allow', 'a,b', '--allow', 'c', 'hi', 'there']), { words: ['hi', 'there'], allow: ['a', 'b', 'c'], allowWrites: false, json: false, message: 'hi there' });
});

test('the pronesia command runs ask through bin/pronesia.mjs without PowerShell', async t => {
  const root = tempRoot(t, 'ask-cli');
  const bridge = bridgeWith(root, [textTurn('Ada 3 RemoteEvent.')], []);
  t.after(() => bridge.close());
  const url = await bridge.listen(0);
  bridge.connect(project, 'studio', 'Kampung Nelayan');
  bridge.ai.setProvider('9router', { apiKey: 'k' });
  bridge.ai.setDefaults('9router', 'model');
  // The token is found through /health (data folder) when PRONESIA_TOKEN is not set.
  const env = { ...process.env, PRONESIA_BRIDGE_URL: url }; delete env.PRONESIA_TOKEN;
  const result = await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [cli, 'ask', 'berapa RemoteEvent?', '--json'], { env, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = ''; let stderr = '';
    child.stdout.on('data', d => { stdout += d; }); child.stderr.on('data', d => { stderr += d; });
    child.on('error', reject); child.on('close', status => resolve({ status, stdout, stderr }));
  });
  assert.equal(result.status, 0, result.stderr);
  const answer = JSON.parse(result.stdout);
  assert.equal(answer.answer, 'Ada 3 RemoteEvent.');
  assert.equal(answer.status, 'completed');
  const help = await new Promise(resolve => { const child = spawn(process.execPath, [cli, '--help']); let s = ''; child.stdout.on('data', d => { s += d; }); child.on('close', () => resolve(s)); });
  assert.match(help, /pronesia ask "<task>"/);
});

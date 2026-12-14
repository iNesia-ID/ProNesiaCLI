import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { App } from '../bridge/server.mjs';
import { callTool } from '../bridge/tools.mjs';

const tmp = prefix => fs.mkdtempSync(path.join(os.tmpdir(), prefix));
const app = () => new App(tmp('pronesia-review-'));

// --- document.md size limit -------------------------------------------------

test('document.md accepts the same size as other documents (up to DOC_MAX)', () => {
  const bridge = app();
  const big = '# Big\n' + 'x'.repeat(150000);
  assert.equal(bridge.store.saveDoc('place_1', 'document.md', big), 'document.md');
  assert.equal(bridge.store.readDoc('place_1', 'document.md'), big);
});

test('an update_document proposal over 100k characters is applied, not left pending', async () => {
  const bridge = app();
  bridge.connect('place_1', 's1', 'Map');
  const run = { id: 'run_1', project: 'place_1', session: 's1' };
  const current = bridge.store.readDoc('place_1', 'document.md');
  const big = '# Big\n' + 'y'.repeat(150000);
  const { id } = await callTool(bridge, run, 'propose_change', { kind: 'update_document', reason: 'grow', source: big, expectedSource: current });
  const result = bridge.decide('place_1', 's1', id, 'apply');
  assert.equal(result.status, 'applied');
  // Applying also appends the generated "Recent applied changes" section.
  assert.ok(bridge.store.readDoc('place_1', 'document.md').startsWith(big));
});

test('a document save that throws marks the proposal failed instead of leaving it pending', async () => {
  const bridge = app();
  bridge.connect('place_1', 's1', 'Map');
  const run = { id: 'run_1', project: 'place_1', session: 's1' };
  const current = bridge.store.readDoc('place_1', 'document.md');
  const { id } = await callTool(bridge, run, 'propose_change', { kind: 'update_document', reason: 'r', source: 'new', expectedSource: current });
  bridge.store.saveDoc = () => { throw new Error('disk full'); };
  const result = bridge.decide('place_1', 's1', id, 'apply');
  assert.equal(result.status, 'failed');
  assert.equal(bridge.proposals.get(id).status, 'failed');
});

// --- chunked uploads ----------------------------------------------------------

const b64 = s => Buffer.from(s).toString('base64');

test('an attachment with a missing chunk is rejected as incomplete', () => {
  const bridge = app();
  const upload = 'upload_missing_1';
  bridge.attachments.chunk('place_1', { upload, index: 0, data: b64('hello ') });
  bridge.attachments.chunk('place_1', { upload, index: 2, data: b64('world!') });
  assert.throws(() => bridge.attachments.commit('place_1', { upload, total: 3, name: 'a.txt' }), /Upload incomplete/);
});

test('a resent attachment chunk is not counted twice toward the size limit', () => {
  const bridge = app();
  const upload = 'upload_retry_1';
  bridge.attachments.chunk('place_1', { upload, index: 0, data: b64('abc') });
  bridge.attachments.chunk('place_1', { upload, index: 0, data: b64('abc') });
  assert.equal(bridge.attachments.uploads.get(upload).size, b64('abc').length);
  const meta = bridge.attachments.commit('place_1', { upload, total: 1, name: 'a.txt' });
  assert.equal(bridge.attachments.textOf('place_1', meta.id), 'abc');
});

test('a snapshot with a missing chunk is rejected as incomplete', () => {
  const bridge = app();
  const upload = 'snap_missing_1';
  const body = JSON.stringify({ scripts: [] });
  bridge.snapshots.chunk('place_1', { upload, index: 0, data: body.slice(0, 5) });
  bridge.snapshots.chunk('place_1', { upload, index: 2, data: body.slice(5) });
  assert.throws(() => bridge.snapshots.commit('place_1', { upload, total: 3 }), /Snapshot upload incomplete/);
});

test('a resent snapshot chunk is not counted twice toward the size limit', () => {
  const bridge = app();
  const upload = 'snap_retry_1';
  const body = JSON.stringify({ scripts: [] });
  bridge.snapshots.chunk('place_1', { upload, index: 0, data: body });
  bridge.snapshots.chunk('place_1', { upload, index: 0, data: body });
  assert.equal(bridge.snapshots.uploads.get(upload).size, body.length);
  assert.equal(bridge.snapshots.commit('place_1', { upload, total: 1 }).snapshot.count, 0);
});

// --- cancelling a CLI run -------------------------------------------------

test('cancelling a CLI run rejects only the Studio commands that run started', async () => {
  const bridge = app();
  bridge.connect('place_1', 's1', 'Map');
  const dir = tmp('pronesia-run-');
  const run = { id: 'run_1', project: 'place_1', session: 's1', status: 'running', events: [], seq: 0, logBytes: 0, logFile: path.join(dir, 'events.jsonl') };
  bridge.runs.set(run.id, run); bridge.tokens.set('tok_1', run);

  // A command from the AI chat tab or a custom plugin (not started by the run).
  const other = bridge.command('place_1', 's1', 'execute_luau', { code: 'print(1)' });
  // A command started by the CLI run through its MCP endpoint.
  const own = bridge.route({ headers: { authorization: 'Bearer tok_1' } },
    { method: 'tools/call', params: { name: 'run_luau', arguments: { code: 'print(2)' } } }, new URL('http://localhost/rpc'));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(bridge.commands.size, 2);

  bridge.cancel(run.id);
  const ownResult = await own;
  assert.equal(ownResult.isError, true);
  assert.match(ownResult.content[0].text, /Task cancelled/);
  assert.equal(bridge.commands.size, 1, 'the other command must stay queued');

  const [left] = bridge.commands.values();
  assert.equal(left.args.code, 'print(1)');
  clearTimeout(left.timer); bridge.commands.delete(left.id); left.resolve('done');
  assert.equal(await other, 'done');
});

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { App } from '../bridge/server.mjs';
import { findProvider } from '../bridge/providers.mjs';

test('AI chat honors the default and configured tool-step budgets', async t => {
  const original = process.env.PRONESIA_AI_MAX_STEPS;
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-ai-steps-'));
  t.after(() => {
    if (original === undefined) delete process.env.PRONESIA_AI_MAX_STEPS;
    else process.env.PRONESIA_AI_MAX_STEPS = original;
    fs.rmSync(root, { recursive: true, force: true });
  });
  const project = 'place_1';
  const studio = {
    listTools: async () => [{ name: 'script_read' }],
    studioId: async () => 'studio-id',
    callRich: async () => ({ text: 'script source', images: [] }),
  };
  for (const [setting, expected] of [[undefined, 60], ['0', 60], ['2.5', 60], ['3', 3]]) {
    if (setting === undefined) delete process.env.PRONESIA_AI_MAX_STEPS;
    else process.env.PRONESIA_AI_MAX_STEPS = setting;
    let requests = 0;
    const bridge = new App(root, { ai: { studio, fetch: async (_, request) => {
      const read = JSON.parse(request.body).tools.find(tool => tool.function.name === 'roblox_script_read');
      assert.match(read.function.description, /For a line range, set should_read_entire_file to false/);
      const tool_calls = [{ index: 0, id: `call-${++requests}`, function: { name: 'roblox_script_read', arguments: '{}' } }];
      const turn = { choices: [{ delta: { tool_calls }, finish_reason: 'tool_calls' }] };
      return new Response(`data: ${JSON.stringify(turn)}\n\ndata: [DONE]\n\n`);
    } } });
    const run = { id: 'run', project, session: 'studio', status: 'running', abort: new AbortController(), seq: 0, events: [] };
    const chat = { id: 'chat', messages: [{ role: 'user', content: 'Inspect scripts' }] };
    await bridge.ai.loop(run, chat, findProvider('9router'), 'test-model');
    assert.equal(run.status, 'completed', JSON.stringify(run.events.at(-1)));
    assert.equal(requests, expected);
    const results = chat.messages.filter(message => message.role === 'tool');
    assert.equal(results.length, expected);
    assert.equal(results.at(-1).content, 'script source');
    assert.ok(run.events.some(event => event.kind === 'notice' && event.text === `Stopped after ${expected} tool steps. Send "continue" to keep going.`));
  }
});

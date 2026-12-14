import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { RobloxMCP } from '../bridge/robloxmcp.mjs';

test('Studio script_read with either range bound overrides conflicting whole-file flags', async () => {
  const studio = new RobloxMCP();
  studio.start = async () => {};
  const requests = [];
  studio.rpc = async (method, params) => {
    assert.equal(method, 'tools/call');
    requests.push(params);
    return { content: [{ type: 'text', text: 'script source' }] };
  };
  const start = { studio_id: 'studio', start_line_one_indexed: 2 };
  const end = { end_line_one_indexed_inclusive: 10 };
  const whole = { target_file: 'ServerScriptService.Example' };
  const wholeExplicit = { ...whole, should_read_entire_file: true };
  const explicit = { ...start, ...end, should_read_entire_file: true };
  const stringTrue = { ...end, should_read_entire_file: 'true' };
  const explicitRange = { ...end, should_read_entire_file: false };
  for (const args of [start, end, whole, wholeExplicit, explicit, stringTrue, explicitRange]) {
    assert.equal(await studio.call('script_read', args), 'script source');
  }
  await studio.call('other_tool', start);
  assert.deepEqual(requests, [
    { name: 'script_read', arguments: { ...start, should_read_entire_file: false } },
    { name: 'script_read', arguments: { ...end, should_read_entire_file: false } },
    { name: 'script_read', arguments: whole },
    { name: 'script_read', arguments: wholeExplicit },
    { name: 'script_read', arguments: { ...explicit, should_read_entire_file: false } },
    { name: 'script_read', arguments: { ...stringTrue, should_read_entire_file: false } },
    { name: 'script_read', arguments: explicitRange },
    { name: 'other_tool', arguments: start },
  ]);
  assert.equal(Object.hasOwn(start, 'should_read_entire_file'), false);
  assert.equal(Object.hasOwn(end, 'should_read_entire_file'), false);
  assert.equal(explicit.should_read_entire_file, true);
  assert.equal(stringTrue.should_read_entire_file, 'true');
});

test('the terminal Studio MCP shim rewrites ranged reads and forwards other messages', () => {
  const args = { start_line_one_indexed: 2, should_read_entire_file: 'true' };
  const messages = [
    { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } },
    { jsonrpc: '2.0', method: 'notifications/initialized' },
    { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'script_read', arguments: args } },
    { jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'other_tool', arguments: args } },
  ];
  const proxy = fileURLToPath(new URL('../bridge/robloxmcp-stdio.mjs', import.meta.url));
  const result = spawnSync(process.execPath, [proxy, process.execPath, '-e', 'process.stdin.pipe(process.stdout)'], {
    input: messages.map(message => JSON.stringify(message) + '\n').join(''),
    encoding: 'utf8',
    timeout: 5000,
  });
  assert.equal(result.error, undefined);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.stdout.trim().split('\n').map(line => JSON.parse(line)), [
    ...messages.slice(0, 2),
    { ...messages[2], params: { ...messages[2].params, arguments: { ...args, should_read_entire_file: false } } },
    messages[3],
  ]);
});

test('Studio subagent token-limit responses retain partial findings without retrying', async () => {
  const studio = new RobloxMCP();
  studio.start = async () => {};
  const message = 'Subagent encountered an error: token_limit Partial result:\n';
  const findings = 'Audited movement.\nInventory still needs review.';
  let calls = 0;
  studio.rpc = async () => {
    calls++;
    return { isError: true, content: [{ type: 'text', text: message + findings }] };
  };
  const result = await studio.callRich('subagent', {});
  assert.match(result.text, /incomplete.*smaller, focused requests/);
  assert.ok(result.text.endsWith(findings));
  assert.equal(calls, 1);
  await assert.rejects(studio.call('other_tool', {}), /Subagent encountered an error: token_limit/);

  studio.rpc = async () => { throw new Error('Runtime error: sabuiltin_Assistant.rbxm.SubagentTool:126: ' + message + findings); };
  assert.equal(await studio.call('subagent', {}), result.text);
  studio.rpc = async () => ({ isError: true, content: [{ type: 'text', text: message }] });
  await assert.rejects(studio.call('subagent', {}), /without returning a partial result.*direct Studio tools/);
  studio.rpc = async () => ({ isError: true, content: [{ type: 'text', text: 'Permission denied' }] });
  await assert.rejects(studio.call('subagent', {}), /Permission denied/);
});

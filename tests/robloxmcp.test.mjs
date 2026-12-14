import test from 'node:test';
import assert from 'node:assert/strict';
import { RobloxMCP } from '../bridge/robloxmcp.mjs';

test('Studio script_read with either range bound defaults to a ranged read', async () => {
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
  const explicit = { ...start, ...end, should_read_entire_file: true };
  const explicitRange = { ...end, should_read_entire_file: false };
  for (const args of [start, end, whole, explicit, explicitRange]) {
    assert.equal(await studio.call('script_read', args), 'script source');
  }
  await studio.call('other_tool', start);
  assert.deepEqual(requests, [
    { name: 'script_read', arguments: { ...start, should_read_entire_file: false } },
    { name: 'script_read', arguments: { ...end, should_read_entire_file: false } },
    { name: 'script_read', arguments: whole },
    { name: 'script_read', arguments: explicit },
    { name: 'script_read', arguments: explicitRange },
    { name: 'other_tool', arguments: start },
  ]);
  assert.equal(Object.hasOwn(start, 'should_read_entire_file'), false);
  assert.equal(Object.hasOwn(end, 'should_read_entire_file'), false);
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

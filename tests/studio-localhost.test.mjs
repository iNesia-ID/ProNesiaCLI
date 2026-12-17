import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { App } from '../bridge/server.mjs';

const repo = fileURLToPath(new URL('../', import.meta.url));
const plugin = fs.readFileSync(path.join(repo, 'dist/ProNesiaCLI.rbxmx'), 'utf8');

// Sends a GET with an exact Host header, the way Studio's HttpService does for http://localhost:38471.
function get(address, port, host) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: address, port, path: '/health', headers: { Host: host } }, res => {
      let body = ''; res.on('data', chunk => { body += chunk; }); res.on('end', () => resolve({ status: res.statusCode, body: JSON.parse(body) }));
    });
    req.on('error', reject); req.end();
  });
}

test('the plugin talks to localhost, because Studio refuses private IPs such as 127.0.0.1', () => {
  assert.match(plugin, /\tself\.url = "http:\/\/localhost:38471"\r\n/);
  assert.doesNotMatch(plugin, /Url = "http:\/\/127\.0\.0\.1|self\.url = "http:\/\/127\.0\.0\.1/);
});

test('the bridge accepts the localhost Host header from Studio and still refuses other hosts and browsers', async t => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia localhost '));
  const app = new App(data);
  t.after(async () => { await app.close().catch(() => {}); fs.rmSync(data, { recursive: true, force: true }); });
  await app.listen(0);
  const { port } = app.server.address();
  assert.equal((await get('127.0.0.1', port, `localhost:${port}`)).body.name, 'ProNesiaCLI');
  assert.equal((await get('127.0.0.1', port, `127.0.0.1:${port}`)).body.name, 'ProNesiaCLI');
  const evil = await get('127.0.0.1', port, `evil.example:${port}`);
  assert.equal(evil.status, 400);
  assert.equal(evil.body.error, 'Invalid host');
  const rebinding = await get('127.0.0.1', port, `localhost.evil.example:${port}`);
  assert.equal(rebinding.body.error, 'Invalid host');
  // On a PC where localhost resolves to the IPv6 loopback first, the bridge answers there too.
  if (app.server6) {
    assert.equal(app.server6.address().port, port);
    assert.equal((await get('::1', port, `localhost:${port}`)).body.name, 'ProNesiaCLI');
  }
  // Node's fetch resolves localhost like Studio does.
  const health = await (await fetch(`http://localhost:${port}/health`)).json();
  assert.equal(health.name, 'ProNesiaCLI');
});

test('a private-address refusal from Studio is reported as Studio blocking, not as a stopped bridge', () => {
  const source = plugin.split('referent="ProNesiaSource_Bridge"')[1].split('</ProtectedString>')[0];
  assert.match(source, /function Bridge\.isBlockedAddress\(message\)[\s\S]+?"private\/reserved"[\s\S]+?"trust check failed"/);
  const request = source.slice(source.indexOf('local ok, response = pcall(HttpService.RequestAsync'));
  const blocked = request.match(/if Bridge\.isBlockedAddress\(message\) then\r\n[\s\S]+?error\(("[^\r\n]+), 0\)\r\n\t\tend/);
  assert.ok(blocked, 'the blocked-address branch comes before the generic error');
  assert.ok(request.indexOf('isBlockedAddress') < request.indexOf('error("Bridge is not running.'));
  // App:connect keeps "Reconnecting…" quietly on "bridge is not running"; this message must not match it.
  assert.doesNotMatch(blocked[1].toLowerCase(), /bridge is not running/);
  assert.match(blocked[1], /Studio blocked the connection to the local bridge/);
});

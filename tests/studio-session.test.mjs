import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { App, TAKEOVER_MS } from '../bridge/server.mjs';

const app = () => new App(fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-session-')));

test('a reopened Studio window takes over the map once the old one stops syncing', () => {
  const bridge = app();
  bridge.connect('place_1', 'old', 'Map');
  assert.throws(() => bridge.connect('place_1', 'new', 'Map'), /another Studio window/);
  bridge.sessions.get('place_1').seen -= TAKEOVER_MS + 1;
  assert.equal(bridge.connect('place_1', 'new', 'Map').connected, true);
  assert.equal(bridge.sessions.get('place_1').id, 'new');
});

test('a window that is still long-polling keeps the map', async () => {
  const bridge = app();
  bridge.connect('place_1', 'live', 'Map');
  const poll = bridge.sync('place_1', 'live', { wait: 200, revision: bridge.revision });
  bridge.sessions.get('place_1').seen -= TAKEOVER_MS + 1;
  assert.throws(() => bridge.connect('place_1', 'other', 'Map'), /another Studio window/);
  await poll;
  assert.equal(bridge.sessions.get('place_1').polling, 0);
});

test('reconnecting the same window keeps its session state', () => {
  const bridge = app();
  bridge.connect('place_1', 'same', 'Map');
  const active = bridge.sessions.get('place_1');
  bridge.connect('place_1', 'same', 'Map 2');
  assert.equal(bridge.sessions.get('place_1'), active);
  assert.equal(active.label, 'Map 2');
});

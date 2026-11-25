import test from 'node:test';
import assert from 'node:assert/strict';
import { VTScreen, charWidth } from '../bridge/vt-screen.mjs';

const text = (screen, row) => screen.lines[row].c.join('').trimEnd();

test('REP repeats the last character so ConPTY borders overwrite old text', () => {
  const screen = new VTScreen(20, 3);
  screen.write('\x1b[1;1Hold queued message');
  screen.write('\x1b[1;1H─\x1b[18b─');
  assert.equal(text(screen, 0), '-'.repeat(20));
});

test('REP without a previous character is ignored', () => {
  const screen = new VTScreen(10, 2);
  screen.write('\x1b[5b');
  assert.equal(text(screen, 0), '');
  assert.equal(screen.x, 0);
});

test('emoji with emoji presentation take two cells like conhost', () => {
  assert.equal(charWidth('✅'), 2);
  assert.equal(charWidth('😀'), 2);
  assert.equal(charWidth('a'), 1);
  assert.equal(charWidth('✓'), 1);
  const screen = new VTScreen(10, 2);
  screen.write('✅ok');
  assert.equal(screen.x, 4);
});

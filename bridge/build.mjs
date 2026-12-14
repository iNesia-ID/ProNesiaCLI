// build.mjs
// A short id of the program files (bridge, Studio plugin, scripts and package.json).
// The version number in package.json stays the same between commits on main, so `pronesia --version`, the bridge's
// /health and the installer use this id to tell an old copy from a new one.
// Usage: node bridge/build.mjs [folder]   prints the id of that folder (default: the folder this file belongs to).
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const SKIP_DIRS = new Set(['node_modules', '__pycache__']);

function walk(root, relative, files) {
  let entries;
  try { entries = fs.readdirSync(path.join(root, relative), { withFileTypes: true }); } catch { return; }
  for (const entry of entries) {
    if (entry.name.startsWith('.')) continue;
    const child = relative ? `${relative}/${entry.name}` : entry.name;
    if (entry.isDirectory()) { if (!SKIP_DIRS.has(entry.name)) walk(root, child, files); }
    else if (entry.isFile()) files.push(child);
  }
}

// The files copied by the installer that make up the program. Data (.pronesia), docs and skills are left out.
export function buildFiles(root) {
  const files = [];
  walk(root, 'bridge', files);
  let scripts = [];
  try { scripts = fs.readdirSync(path.join(root, 'scripts'), { withFileTypes: true }); } catch { /* none */ }
  for (const entry of scripts) if (entry.isFile() && /\.(ps1|vbs)$/i.test(entry.name)) files.push(`scripts/${entry.name}`);
  for (const file of ['dist/ProNesiaCLI.rbxmx', 'package.json']) if (fs.existsSync(path.join(root, file))) files.push(file);
  // Plain code-point order, so every machine and locale gets the same id.
  return files.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
}

export function buildId(root = path.resolve(here, '..')) {
  const files = buildFiles(root);
  if (!files.length) throw new Error(`No ProNesiaCLI program files in ${root}`);
  const hash = crypto.createHash('sha256');
  for (const file of files) {
    const data = fs.readFileSync(path.join(root, file));
    hash.update(`${file}\0${data.length}\0`);
    hash.update(data);
  }
  return hash.digest('hex').slice(0, 12);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { process.stdout.write(`${buildId(path.resolve(process.argv[2] || path.join(here, '..')))}\n`); }
  catch (error) { process.stderr.write(`${error.message}\n`); process.exitCode = 1; }
}

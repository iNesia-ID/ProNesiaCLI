import fs from 'node:fs';

export function packLuau(source) {
  return source.split(/\r?\n/)
    .map(line => line.replace(/--.*$/, '').trim())
    .filter(Boolean)
    .join(' ');
}
export const BUILD_KIT = packLuau(fs.readFileSync(new URL('./buildkit.luau', import.meta.url), 'utf8'));

export function usesBuildKit(code) {
  return typeof code === 'string' && /\bBuild\s*[.:]/.test(code) && !/\blocal\s+Build\s*=/.test(code);
}
export function withBuildKit(code) {
  return usesBuildKit(code) ? `${BUILD_KIT} ${code}` : code;
}
// Luau string literal using only decimal escapes (safe for any instance name).
export function luauString(value) {
  return '"' + [...Buffer.from(String(value), 'utf8')].map(b =>
    b >= 32 && b < 127 && b !== 34 && b !== 92 ? String.fromCharCode(b) : '\\' + String(b).padStart(3, '0')).join('') + '"';
}
// Read-only quality check of a model (path of exact names, or the current Studio selection).
export function inspectCode(path) {
  const names = Array.isArray(path) && path.length ? path : null;
  const find = names
    ? `local target = game for _, name in ipairs({${names.map(luauString).join(', ')}}) do target = target:FindFirstChild(name) or error("Not found: " .. name) end`
    : 'local target = game:GetService("Selection"):Get()[1] or error("Select a model in Studio or pass path")';
  return `${BUILD_KIT} ${find} return Build.report(target)`;
}

// How every agent (built-in AI and CLIs) should build 3D models. tool = the name of the Luau-running tool it has.
export const BUILD_RULES = tool => [
  '3D modeling — build like a professional Roblox modeler. Work from the real object (or the reference image), not from templates or typical sizes:',
  '(1) Before code, picture the object: its parts, their proportions to each other, colours and materials. Sizes follow the object; 1 stud ≈ 28 cm and a player is about 5 studs tall when you need a scale.',
  `(2) Build with ${tool}. The Build kit is preloaded whenever the code uses Build. (no require); read_skill("roblox-3d-modeling") once per chat for its API. Mix in plain Luau wherever that gives a more faithful shape. Big builds go in stages (main structure, then details on the same model with Build.get) so no call is cut off.`,
  '(3) Basic rules: walls are always 0.5 studs thick. Everything precise: parts meet exactly with no gaps, nothing floating, no overlapping faces that flicker; doors and windows are openings cut in the wall and filled to the exact size of the hole. Buildings in order: foundation, walls, floors, roof, then doors/windows and accessories.',
  '(4) Per part: every part sits in a named group by its role (group option), so the Explorer shows the model part by part. Static multi-part details may share a union key to cut the part count; never union glass, lights, doors, wheels or moving parts.',
  '(5) End with return Build.finish(m) and fix every Issue in its report before you answer.',
].join(' ');

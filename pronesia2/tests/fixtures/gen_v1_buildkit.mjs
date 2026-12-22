// Membuat v1_buildkit.json dari Build kit v1: node pronesia2/tests/fixtures/gen_v1_buildkit.mjs
import { BUILD_KIT, inspectCode, BUILD_RULES, usesBuildKit } from '../../../bridge/buildkit.mjs';
import fs from 'node:fs';

const strip = code => code.slice(BUILD_KIT.length + 1);
const cases = ['local m = Build.model("K")', 'return Build:finish(m)', 'local x = MyBuild.part()', 'local Build = require(x) Build.part()',
  'notlocal Build = 1 Build.part()', 'x=1\nBuild\n.part()', 'local\tBuild\n= 3 Build.x()'];
const out = {
  kit: BUILD_KIT,
  inspect: strip(inspectCode(['Workspace', 'Rumah "A"\\é'])),
  inspectSel: strip(inspectCode([])),
  rules: BUILD_RULES('run_luau'),
  uses: cases.map(c => [c, usesBuildKit(c)]),
};
fs.writeFileSync(new URL('./v1_buildkit.json', import.meta.url), JSON.stringify(out, null, 1));

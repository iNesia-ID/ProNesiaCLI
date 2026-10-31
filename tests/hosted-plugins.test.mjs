import test from 'node:test';
import assert from 'node:assert/strict';
import { callTool, TOOLS } from '../bridge/tools.mjs';
import { hostedExample, pluginReference, PLUGIN_RULE } from '../bridge/plugins.mjs';

test('full plugin install dispatches to Studio, without using bridge command storage', async () => {
 const seen=[]; const app={async command(...args){seen.push(args);return {installed:true,executed:false}}};
 const packageJSON=JSON.stringify(hostedExample());
 const result=await callTool(app,{project:'p',session:'s'},'manage_hosted_plugin',{operation:'install',package:packageJSON,expectedVersion:1});
 assert.equal(result.executed,false);
 assert.equal(seen[0][2],'hosted_plugin');
 assert.equal(seen[0][3].package.files.main.includes('ctx.panel'),true);
 assert.equal(seen[0][3].expectedVersion,1);
});
test('invalid hosted requests never dispatch',async()=>{
 let calls=0; const app={async command(){calls++}}; const run={project:'p',session:'s'};
 await assert.rejects(callTool(app,run,'manage_hosted_plugin',{operation:'execute'}),/Invalid/);
 await assert.rejects(callTool(app,run,'manage_hosted_plugin',{operation:'toggle',id:'demo',enabled:'false'}),/boolean/);
 await assert.rejects(callTool(app,run,'manage_hosted_plugin',{operation:'install',package:'invalid'}));
 await assert.rejects(callTool(app,run,'read_hosted_plugin',{id:'../escape'}),/identifier/);
 assert.equal(calls,0);
});
test('hosted read and lifecycle operations target selected Studio session',async()=>{
 const seen=[];const app={async command(...args){seen.push(args);return {}}};const run={project:'map',session:'window'};
 await callTool(app,run,'list_hosted_plugins');
 await callTool(app,run,'read_hosted_plugin',{id:'example'});
 for(const operation of ['open','stop','rollback','remove','toggle']) await callTool(app,run,'manage_hosted_plugin',{operation,id:'example',enabled:false});
 assert.deepEqual(seen.map(x=>x[3].operation),['list','export','open','stop','rollback','remove','toggle']);
 assert.ok(seen.every(x=>x[0]==='map'&&x[1]==='window'));
});
test('AI reference and complete example match hosted package contract',()=>{
 const example=hostedExample();
 assert.equal(example.format,'nesia-plugin-v1'); assert.ok(example.files[example.entry]);
 assert.equal(Object.keys(example.files).length,2);
 assert.match(example.files.main,/ctx\.undo/);assert.match(example.files.main,/ctx\.setSetting/);
 assert.match(pluginReference(),/no bridge/); assert.match(PLUGIN_RULE,/do not substitute legacy/);
 const names=TOOLS.map(t=>t.name);assert.equal(new Set(names).size,names.length);
 assert.equal(TOOLS.find(t=>t.name==='manage_hosted_plugin').annotations.readOnlyHint,false);
});

test('new install accepts omitted or zero version and refresh needs no id',async()=>{
 const seen=[]; const app={async command(...args){seen.push(args[3]);return {}}};const run={project:'p',session:'s'};
 await callTool(app,run,'manage_hosted_plugin',{operation:'install',package:JSON.stringify(hostedExample())});
 await callTool(app,run,'manage_hosted_plugin',{operation:'install',package:JSON.stringify(hostedExample()),expectedVersion:0});
 await callTool(app,run,'manage_hosted_plugin',{operation:'refresh'});
 assert.equal('expectedVersion' in seen[0],false);
 assert.equal(seen[1].expectedVersion,0);
 assert.deepEqual(seen[2],{operation:'refresh'});
 await assert.rejects(callTool(app,run,'manage_hosted_plugin',{operation:'install',package:JSON.stringify(hostedExample()),expectedVersion:-1}),/Invalid expectedVersion/);
});

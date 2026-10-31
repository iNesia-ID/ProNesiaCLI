import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Plugins } from '../bridge/plugins.mjs';
import { Store } from '../bridge/store.mjs';
import { App } from '../bridge/server.mjs';
import { McpHub } from '../bridge/mcphub.mjs';

test('plugins persist per project, reject stale edits and disabled execution', async () => {
 const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-plugins-'));
 try {
  const calls = []; const app = {store: new Store(root), wake() {}, async command(...args) { calls.push(args); return args[2] === 'validate_custom_plugin' ? {valid:true} : {output:'ok'}; }};
  const plugins = new Plugins(app);
  const saved = plugins.save('alpha', {name:'Hello', code:'print("hello")'});
  assert.equal(new Plugins(app).list('alpha')[0].code, saved.code);
  assert.deepEqual(plugins.list('beta'), []);
  assert.throws(() => plugins.save('alpha', {...saved, expectedVersion:0}), /changed/);
  assert.equal(plugins.save('alpha', {...saved, expectedVersion:1}).version, 2);
  assert.equal((await plugins.run('alpha', 'session', saved.id)).output, 'ok');
  assert.equal(calls[0][2], 'validate_custom_plugin');
  assert.equal(calls[1][2], 'execute_luau');
  plugins.toggle('alpha', saved.id, false);
  await assert.rejects(plugins.run('alpha','session',saved.id), /disabled/);
  assert.throws(() => plugins.list('../escape'), /identifier/);
 } finally { fs.rmSync(root, {recursive:true, force:true}); }
});
test('terminal RPC exposes external tools and preserves image results', async () => {
 const external = {name:'mcp_rea_inspect', server:'rea', original:'inspect', inputSchema:{type:'object'}};
 const app = {tokens:new Map([['token',{status:'running',project:'p',session:'s'}]]), session() {}, mcp:{async tools(){return [external]}, async call(server,name){assert.equal(server,'rea');assert.equal(name,'inspect');return {text:'result',images:[{mimeType:'image/png',data:'abc'}]}}}};
 const req = {headers:{authorization:'Bearer token'}};
 const list = await App.prototype.route.call(app,req,{method:'tools/list'},{pathname:'/rpc'});
 assert.ok(list.tools.some(t=>t.name===external.name));
 const result = await App.prototype.route.call(app,req,{method:'tools/call',params:{name:external.name}},{pathname:'/rpc'});
 assert.equal(result.content[1].type,'image');
 app.mcp.tools=async()=>[];
 assert.equal((await App.prototype.route.call(app,req,{method:'tools/call',params:{name:external.name}},{pathname:'/rpc'})).isError,true);
});
test('MCP discovery reads pages beyond 80 tools', async () => {
 const hub = {toolCache:new Map(), config:()=>({servers:{rea:{}}}), client:()=>({request:async(method,args)=> args.cursor ? {tools:[{name:'last'}]} : {tools:Array.from({length:90},(_,i)=>({name:'tool'+i})),nextCursor:'next'}})};
 const tools = await McpHub.prototype.serverTools.call(hub,'rea');
 assert.equal(tools.length,91); assert.equal(tools[90].original,'last');
});

test('compilation failure prevents execution and edits invalidate evidence', async () => {
 const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-validation-'));
 try {
  let calls = 0;
  const app = {store:new Store(root),wake(){},async command(){ calls++; return {valid:false,error:'bad syntax'}; }};
  const plugins = new Plugins(app), saved = plugins.save('p',{name:'Broken',code:'if'});
  const result = await plugins.validate('p','s',saved.id);
  assert.equal(result.executed,false); assert.equal(result.valid,false);
  await assert.rejects(plugins.run('p','s',saved.id),/bad syntax/);
  assert.equal(calls,2);
  const edited = plugins.save('p',{...saved,code:'return 1',expectedVersion:1});
  assert.equal(edited.validation,undefined); assert.equal(edited.lastRun,undefined);
 } finally { fs.rmSync(root,{recursive:true,force:true}); }
});

test('in-flight validation cannot certify newer code or execute disabled commands', async () => {
 const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-race-'));
 try {
  let finish; let calls = 0;
  const app = {store:new Store(root),wake(){},command(){ calls++; return new Promise(resolve=>{finish=resolve}); }};
  const plugins = new Plugins(app), saved = plugins.save('p',{name:'Command',code:'return 1'});
  const pending = plugins.validate('p','s',saved.id);
  plugins.save('p',{...saved,code:'return 2',expectedVersion:1}); finish({valid:true}); await pending;
  assert.equal(plugins.list('p')[0].validation,undefined);
  const running = plugins.run('p','s',saved.id);
  await assert.rejects(plugins.run('p','s',saved.id),/already running/);
  plugins.toggle('p',saved.id,false); finish({valid:true});
  await assert.rejects(running,/disabled during compilation/);
  assert.equal(calls,2);
 } finally { fs.rmSync(root,{recursive:true,force:true}); }
});

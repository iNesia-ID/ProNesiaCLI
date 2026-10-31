import test from 'node:test';
import assert from 'node:assert/strict';
import { explainStudioError, studioErrorHint } from '../bridge/studio-diagnostics.mjs';
import { RobloxMCP } from '../bridge/robloxmcp.mjs';

test('reported engine errors retain original evidence and receive distinct diagnostics',()=>{
 const cases=[
  ["AssistantCommand:4: invalid argument #1 to 'pairs' (table expected, got string)",/JSONDecode/],
  ['CSG API requires at least one object to be linked to a DataModel',/IsDescendantOf/],
  ['CreateEditableMeshFromPartAsync is not a valid member of AssetService "AssetService"',/MeshContent/],
 ];
 for(const [error,pattern] of cases){assert.ok(explainStudioError(error).startsWith(error));assert.match(studioErrorHint(error),pattern);}
 assert.equal(explainStudioError('unrelated error'),'unrelated error');
 assert.equal(studioErrorHint("invalid argument #1 to 'pairs' (table expected, got nil)"),'');
});
test('Studio MCP returns failure with guidance without retrying mutations',async()=>{
 let calls=0;
 const client={async start(){},async rpc(){calls++;return {isError:true,content:[{type:'text',text:'CSG API requires at least one object to be linked to a DataModel'}]}}};
 await assert.rejects(RobloxMCP.prototype.callRich.call(client,'execute_luau',{code:'example'}),/ProNesia diagnosis:.*CSG operands/s);
 assert.equal(calls,1);
});
test('successful Studio output containing error-like text is not treated as a failed call',async()=>{
 const client={async start(){},async rpc(){return {content:[{type:'text',text:'Example: CSG API requires at least one object to be linked to a DataModel'}]}}};
 const result=await RobloxMCP.prototype.callRich.call(client,'execute_luau',{});
 assert.equal(result.text.includes('ProNesia diagnosis:'),false);
});

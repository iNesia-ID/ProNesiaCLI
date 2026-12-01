import readline from 'node:readline';
import { VERSION } from './version.mjs';
const url = process.env.PRONESIA_BRIDGE_URL;
const token = process.env.PRONESIA_RUN_TOKEN;
if (!url || !token) { process.stderr.write('Launch this MCP server through ProNesiaCLI.\n'); process.exit(1); }
const send = message => process.stdout.write(JSON.stringify(message) + '\n');
async function handle(message) {
  if (message.id === undefined) return;
  try {
    let result;
    if (message.method === 'initialize') result = {
      protocolVersion: ['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05'].includes(message.params?.protocolVersion) ? message.params.protocolVersion : '2025-03-26',
      capabilities: { tools: {} }, serverInfo: { name: 'ProNesiaCLI', version: VERSION },
      instructions: 'Before project work, read get_context (section: "work") and check the live map with project_tree. Plan, verify and save a short handoff with remember_work. Follow the client’s review mode; never claim a pending proposal has been applied.',
    };
    else if (message.method === 'ping') result = {};
    else if (['tools/list', 'tools/call'].includes(message.method)) {
      const response = await fetch(`${url}/rpc`, {
        method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
        body: JSON.stringify({ method: message.method, params: message.params }), signal: AbortSignal.timeout(170000),
      });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || `Bridge returned ${response.status}`);
      result = data;
    } else { send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'Method not found' } }); return; }
    send({ jsonrpc: '2.0', id: message.id, result });
  } catch (error) {
    if (message.method === 'tools/call') send({ jsonrpc: '2.0', id: message.id, result: { isError: true, content: [{ type: 'text', text: error.message }] } });
    else send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: error.message } });
  }
}
const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
input.on('line', line => {
  if (line.length > 1000000) { process.stderr.write('MCP input too large\n'); return; }
  try { void handle(JSON.parse(line)); }
  catch { send({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }); }
});

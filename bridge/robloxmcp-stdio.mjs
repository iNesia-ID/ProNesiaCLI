import { spawn } from 'node:child_process';
import readline from 'node:readline';
import { pipeline } from 'node:stream';
import { normalizeStudioToolArgs } from './robloxmcp.mjs';

const [command, ...args] = process.argv.slice(2);
const studio = spawn(command, args, { windowsHide: true, stdio: ['pipe', 'inherit', 'inherit'] });
const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });

async function* requests() {
  for await (const line of input) {
    let message;
    try { message = JSON.parse(line); } catch { /* let Studio handle malformed messages */ }
    if (message?.method === 'tools/call' && message.params) {
      const args = normalizeStudioToolArgs(message.params.name, message.params.arguments);
      if (args !== message.params.arguments) {
        message.params.arguments = args;
        yield JSON.stringify(message) + '\n';
        continue;
      }
    }
    yield line + '\n';
  }
}

pipeline(requests(), studio.stdin, error => {
  if (error && !['EPIPE', 'ERR_STREAM_PREMATURE_CLOSE'].includes(error.code)) {
    process.stderr.write(`Studio MCP input failed: ${error.message}\n`);
    process.exitCode = 1;
  }
});
studio.on('error', error => {
  process.stderr.write(`Studio MCP launch failed: ${error.message}\n`);
  input.close();
  process.exitCode = 1;
});
studio.on('exit', code => {
  input.close();
  process.exitCode ||= code ?? 1;
});

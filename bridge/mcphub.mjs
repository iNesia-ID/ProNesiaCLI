import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import readline from 'node:readline';
import { spawn, spawnSync } from 'node:child_process';
import { check, atomic, readJSON } from './store.mjs';
import { FigmaApi, FIGMA_TOOLS, runFigmaTool } from './figma.mjs';
import { VERSION } from './version.mjs';
import { normalizeStudioToolArgs, SCRIPT_READ_RANGE_RULE } from './robloxmcp.mjs';

const PROTOCOL = '2025-06-18';
const CLIENT = { name: 'ProNesiaCLI', version: VERSION };
const isStudioScriptRead = (name, schema) => ['script_read', 'roblox_script_read'].includes(name) &&
  ['start_line_one_indexed', 'end_line_one_indexed_inclusive', 'should_read_entire_file'].every(key => Object.hasOwn(schema?.properties || {}, key));
// cmd.exe metacharacters, escaped with ^ (same rules as cross-spawn). A .cmd/.bat launcher (npx.cmd) makes cmd parse
// the arguments a second time, so they are escaped twice there.
const CMD_META = /([()\][%!^"`<>&|;, *?])/g;
export function cmdArg(value, launcher) {
  let arg = `"${String(value).replace(/(\\*)"/g, '$1$1\\"').replace(/(\\*)$/, '$1$1')}"`.replace(CMD_META, '^$1');
  if (launcher) arg = arg.replace(CMD_META, '^$1');
  return arg;
}
// Windows: .exe runs directly; npx/uvx/.cmd launchers go through cmd.exe with every argument escaped, so a pasted
// connector config cannot chain extra shell commands.
export function windowsSpawnSpec(command, args, env, resolve = name => spawnSync('where.exe', [name], { encoding: 'utf8', windowsHide: true, timeout: 3000, env }).stdout) {
  let file = command;
  if (!/[\\/]/.test(command)) file = String(resolve(command) || '').trim().split(/\r?\n/).find(p => /\.(exe|cmd|bat)$/i.test(p));
  check(file, `MCP command not found: ${command}`);
  if (/\.exe$/i.test(file)) return { command: file, args, options: {} };
  const launcher = /\.(cmd|bat)$/i.test(file);
  const line = [file.replace(CMD_META, '^$1'), ...args.map(arg => cmdArg(arg, launcher))].join(' ');
  return { command: env.ComSpec || process.env.ComSpec || 'cmd.exe', args: ['/d', '/s', '/c', `"${line}"`], options: { windowsVerbatimArguments: true } };
}
// Connector catalog shown in the Connectors tab (one click each). Remote servers sign in with OAuth in the browser,
// "token" ones ask for an access token, local ones run a command on this PC.
export const CONNECTORS = [
  { id: 'figma', name: 'Figma', category: 'Design', type: 'builtin', auth: 'token',
    tokenLabel: 'Figma personal access token',
    tokenHelp: 'In Figma: avatar > Settings > Security > Personal access tokens > Generate new token (File content: read-only). Works on every plan.',
    description: 'Paste a Figma link and the AI reads the frame (layers, auto-layout, colours, fonts, a render) and rebuilds it as Roblox GUI; icons export straight to Roblox.' },
  { id: 'figma-desktop', name: 'Figma Desktop', category: 'Design', type: 'http', url: 'http://127.0.0.1:3845/mcp', auth: 'none',
    description: 'Figma through the desktop app, no sign-in: in Figma open Preferences > Enable Dev Mode MCP Server, keep the file open.' },
  { id: 'canva', name: 'Canva', category: 'Design', soon: true, type: 'http', url: 'https://mcp.canva.com/mcp', auth: 'oauth',
    description: 'Find and export your Canva designs — icons, banners, thumbnails and game passes art.' },
  { id: 'blender', name: 'Blender', category: '3D', soon: true, type: 'stdio', command: 'uvx', args: ['blender-mcp'], auth: 'none',
    description: 'Let the AI model meshes in Blender on this PC. Needs Blender with the blender-mcp add-on running and uv (astral.sh/uv) installed.' },
  { id: 'notion', name: 'Notion', category: 'Docs', soon: true, type: 'http', url: 'https://mcp.notion.com/mcp', auth: 'oauth',
    description: 'Read and update your game design docs, wikis and task boards.' },
  { id: 'linear', name: 'Linear', category: 'Tasks', soon: true, type: 'http', url: 'https://mcp.linear.app/mcp', auth: 'oauth',
    description: 'Issues, bugs and the roadmap of your game team.' },
  { id: 'github', name: 'GitHub', category: 'Code', soon: true, type: 'http', url: 'https://api.githubcopilot.com/mcp/', auth: 'token',
    tokenLabel: 'GitHub personal access token', tokenHelp: 'Create one at github.com/settings/personal-access-tokens (repository read/write as needed).',
    description: 'Repositories, issues and pull requests — handy for Rojo projects.' },
  { id: 'context7', name: 'Context7', category: 'Docs', soon: true, type: 'http', url: 'https://mcp.context7.com/mcp', auth: 'none',
    description: 'Up-to-date documentation of libraries and APIs for the AI.' },
];
export const PRESETS = Object.fromEntries(CONNECTORS.filter(c => c.type !== 'builtin').map(c => [c.id, { name: c.id, type: c.type, url: c.url, command: c.command, args: c.args, note: c.description }]));
const slug = value => String(value || '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 30);
export const toolName = (server, tool) => `mcp_${server.replace(/-/g, '_')}_${tool}`.replace(/[^\w-]/g, '_').slice(0, 64);

class AuthNeeded extends Error {
  constructor(header) { super('This server needs you to sign in (MCP servers tab > Sign in).'); this.name = 'AuthNeeded'; this.header = header || ''; }
}

// stdio: JSON-RPC lines over a child process.
class StdioClient {
  constructor(spec) { this.spec = spec; this.child = null; this.pending = new Map(); this.nextId = 1; }
  async start() {
    if (this.child && this.ready) return this.ready;
    const { command, args = [], env = {}, cwd } = this.spec;
    const childEnv = { ...process.env, ...env };
    const launch = process.platform === 'win32' ? windowsSpawnSpec(command, args.map(String), childEnv) : { command, args, options: {} };
    const child = spawn(launch.command, launch.args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'], env: childEnv, cwd: cwd || undefined, ...launch.options });
    this.child = child; this.stderr = '';
    readline.createInterface({ input: child.stdout }).on('line', line => {
      let message; try { message = JSON.parse(line); } catch { return; }
      const waiter = message.id !== undefined && this.pending.get(message.id);
      if (!waiter) return;
      this.pending.delete(message.id); clearTimeout(waiter.timer);
      if (message.error) waiter.reject(new Error(message.error.message || 'MCP error')); else waiter.resolve(message.result);
    });
    child.stderr.on('data', chunk => { this.stderr = (this.stderr + chunk).slice(-2000); });
    child.stdin.on('error', () => {});
    const reset = error => {
      if (this.child !== child) return;
      this.child = null; this.ready = null;
      for (const waiter of this.pending.values()) { clearTimeout(waiter.timer); waiter.reject(error || new Error(`MCP server stopped${this.stderr ? ': ' + this.stderr.trim().split('\n').pop() : ''}`)); }
      this.pending.clear();
    };
    child.on('exit', () => reset()); child.on('error', reset);
    this.ready = (async () => {
      await this.rpc('initialize', { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: CLIENT }, 60000);
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n');
    })();
    this.ready.catch(reset);
    return this.ready;
  }
  rpc(method, params, timeout = 180000) {
    return new Promise((resolve, reject) => {
      if (!this.child) { reject(new Error('MCP server is not running')); return; }
      const id = this.nextId++;
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`MCP server timed out on ${method}`)); }, timeout);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    });
  }
  async request(method, params, timeout) { await this.start(); return this.rpc(method, params, timeout); }
  stop() { try { this.child?.kill(); } catch { /* ignore */ } this.child = null; this.ready = null; }
}

// Streamable HTTP: POST JSON-RPC, the answer comes as JSON or as an SSE stream; Mcp-Session-Id is kept.
class HttpClient {
  constructor(spec, hub) { this.spec = spec; this.hub = hub; this.session = null; this.nextId = 1; this.ready = null; }
  headers() {
    const auth = this.hub.auth(this.spec.name);
    return { 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': PROTOCOL,
      ...(this.spec.headers || {}), ...(auth?.accessToken ? { authorization: `Bearer ${auth.accessToken}` } : {}),
      ...(this.session ? { 'mcp-session-id': this.session } : {}) };
  }
  async post(message, timeout = 180000, retried = false) {
    await this.hub.refreshIfNeeded(this.spec.name);
    const response = await this.hub.fetch(this.spec.url, { method: 'POST', headers: this.headers(), body: JSON.stringify(message), signal: AbortSignal.timeout(timeout) });
    if (response.status === 401) {
      if (!retried && await this.hub.refresh(this.spec.name)) return this.post(message, timeout, true);
      throw new AuthNeeded(response.headers.get('www-authenticate'));
    }
    if (response.status === 404 && this.session && !retried) { this.session = null; this.ready = null; await this.start(); return this.post(message, timeout, true); }
    const session = response.headers.get('mcp-session-id'); if (session) this.session = session;
    if (message.id === undefined) return null;
    if (!response.ok) throw new Error(`MCP server returned ${response.status}: ${(await response.text()).slice(0, 300)}`);
    const type = response.headers.get('content-type') || '';
    if (type.includes('text/event-stream')) return readSse(response, message.id);
    const body = await response.json();
    const reply = Array.isArray(body) ? body.find(m => m.id === message.id) : body;
    if (reply?.error) throw new Error(reply.error.message || 'MCP error');
    return reply?.result;
  }
  async start() {
    if (this.ready) return this.ready;
    this.ready = (async () => {
      await this.post({ jsonrpc: '2.0', id: this.nextId++, method: 'initialize', params: { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: CLIENT } }, 60000);
      await this.post({ jsonrpc: '2.0', method: 'notifications/initialized' }, 30000);
    })();
    this.ready.catch(() => { this.ready = null; });
    return this.ready;
  }
  async request(method, params, timeout) { await this.start(); return this.post({ jsonrpc: '2.0', id: this.nextId++, method, params }, timeout); }
  stop() { this.ready = null; this.session = null; }
}
async function readSse(response, id) {
  const reader = response.body.getReader(); const decoder = new TextDecoder(); let buffer = '';
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let index;
    while ((index = buffer.search(/\r?\n\r?\n/)) !== -1) {
      const chunk = buffer.slice(0, index); buffer = buffer.slice(index).replace(/^\r?\n\r?\n/, '');
      const data = chunk.split(/\r?\n/).filter(l => l.startsWith('data:')).map(l => l.slice(5).trimStart()).join('\n');
      if (!data) continue;
      let message; try { message = JSON.parse(data); } catch { continue; }
      if (message.id === id) {
        try { await reader.cancel(); } catch { /* ignore */ }
        if (message.error) throw new Error(message.error.message || 'MCP error');
        return message.result;
      }
    }
  }
  throw new Error('MCP server closed the stream without an answer');
}

export class McpHub {
  constructor(app, options = {}) {
    this.app = app; this.fetch = options.fetch || fetch; this.clients = new Map(); this.toolCache = new Map(); this.logins = new Map();
    this.openBrowser = options.openBrowser || (url => {
      // rundll32 opens the default browser without cmd.exe re-parsing the "&" in the URL.
      if (process.platform === 'win32') spawn('rundll32.exe', ['url.dll,FileProtocolHandler', url], { detached: true, windowsHide: true, stdio: 'ignore' }).unref();
    });
    this.redirectBase = options.redirectBase || null;
  }
  file() { return path.join(this.app.store.root, 'mcp.json'); }
  config() { const value = readJSON(this.file(), { servers: {} }); value.servers ||= {}; return value; }
  saveConfig(config) { atomic(this.file(), JSON.stringify(config, null, 2)); }
  auth(name) { return this.config().servers[name]?.auth || null; }
  setAuth(name, auth) { const config = this.config(); if (config.servers[name]) { config.servers[name].auth = auth; this.saveConfig(config); } }

  // Accepts one server ({ name, type, url | command, args, env, headers }), a preset name, or a Claude-Desktop style
  // { "mcpServers": { name: { command, args, env } | { url, headers } } } block.
  upsert(input) {
    let entries = [];
    if (typeof input === 'string') {
      const text = input.trim();
      if (PRESETS[text]) entries = [{ ...PRESETS[text] }];
      else { let parsed; try { parsed = JSON.parse(text); } catch { throw new Error('Paste a JSON block like {"mcpServers": {...}} or pick a preset'); } return this.upsert(parsed); }
    } else if (input?.mcpServers || input?.servers) {
      entries = Object.entries(input.mcpServers || input.servers).map(([name, spec]) => ({ name, ...spec }));
    } else entries = [input];
    check(entries.length > 0 && entries.length <= 20, 'Nothing to add');
    const config = this.config(); const added = [];
    for (const entry of entries) {
      const name = slug(entry.name);
      check(name, 'Each server needs a name');
      check(name !== 'roblox' && name !== 'pronesia', `"${name}" is reserved`);
      const url = entry.url || entry.serverUrl;
      let spec;
      if (url) {
        check(/^https?:\/\/[^\s]+$/.test(url), `${name}: url must start with http:// or https://`);
        check(url.startsWith('https://') || /^http:\/\/(127\.0\.0\.1|localhost)[:/]/.test(url), `${name}: remote servers must use https://`);
        spec = { name, type: 'http', url, headers: typeof entry.headers === 'object' && entry.headers ? entry.headers : undefined };
      } else {
        check(typeof entry.command === 'string' && entry.command.trim(), `${name}: needs a command (stdio) or a url (http)`);
        spec = { name, type: 'stdio', command: entry.command.trim(), args: Array.isArray(entry.args) ? entry.args.map(String) : [],
          env: typeof entry.env === 'object' && entry.env ? Object.fromEntries(Object.entries(entry.env).map(([k, v]) => [k, String(v)])) : undefined, cwd: entry.cwd };
      }
      const old = config.servers[name];
      config.servers[name] = { ...spec, enabled: entry.enabled !== false, note: entry.note || PRESETS[name]?.note, auth: old && old.url === spec.url ? old.auth : undefined };
      this.reset(name); added.push(name);
    }
    this.saveConfig(config);
    return { added, servers: this.summary() };
  }
  // Catalog merged with what is set up; custom = servers added by JSON that are not in the catalog.
  connectors() {
    const summary = this.summary();
    return {
      connectors: CONNECTORS.map(c => {
        const s = summary.find(x => x.name === c.id && (c.type !== 'builtin' || x.type === 'builtin'));
        return { id: c.id, name: c.name, category: c.category, description: c.description, auth: c.auth, soon: !!c.soon, tokenLabel: c.tokenLabel || null, tokenHelp: c.tokenHelp || null,
          added: !!s, status: s ? s.status : 'not added', account: s ? this.toolCache.get(c.id)?.account || null : null, tools: s?.tools || 0, error: s?.error || null, enabled: s ? s.enabled : false };
      }),
      custom: summary.filter(s => !CONNECTORS.some(c => c.id === s.name)),
    };
  }
  async connect(id, token) {
    const c = CONNECTORS.find(x => x.id === id); check(c, 'Unknown connector');
    check(!c.soon, `${c.name} is coming soon`);
    if (c.type === 'builtin') {
      const old = this.config().servers[id];
      const value = String(token || '').trim() || (old?.type === 'builtin' ? old.token : '');
      check(value, `${c.tokenLabel} required`);
      const config = this.config();
      config.servers[id] = { name: id, type: 'builtin', token: value, enabled: true, note: c.description };
      this.saveConfig(config); this.reset(id);
    } else if (c.auth === 'token') {
      const value = String(token || '').trim() || String(this.config().servers[id]?.headers?.Authorization || '').replace(/^Bearer /, '');
      check(value, `${c.tokenLabel} required`);
      this.upsert({ name: id, url: c.url, headers: { Authorization: `Bearer ${value}` }, note: c.description });
    } else this.upsert({ ...PRESETS[id], name: id });
    const server = await this.test(id);
    if (server.status === 'needs-login') {
      const login = await this.login(id);
      return { status: 'signing-in', message: `Finish signing in to ${c.name} in the browser that just opened.`, url: login.url, ...this.connectors() };
    }
    return { status: server.status, message: server.status === 'connected' ? `${c.name} connected — ${server.tools} tools for the AI.` : `${c.name}: ${server.error || server.status}`, ...this.connectors() };
  }
  remove(name) { const config = this.config(); delete config.servers[name]; this.saveConfig(config); this.reset(name); return { servers: this.summary(), ...this.connectors() }; }
  toggle(name, enabled) {
    const config = this.config(); check(config.servers[name], 'Unknown MCP server');
    config.servers[name].enabled = enabled === true; this.saveConfig(config); this.reset(name); return { servers: this.summary() };
  }
  reset(name) { this.clients.get(name)?.stop(); this.clients.delete(name); this.toolCache.delete(name); }
  stopAll() { for (const name of [...this.clients.keys()]) this.reset(name); }
  client(name) {
    check(this.config().servers[name]?.type !== 'builtin', 'Built-in connector');
    let client = this.clients.get(name);
    if (!client) {
      const spec = this.config().servers[name]; check(spec, 'Unknown MCP server');
      client = spec.type === 'stdio' ? new StdioClient(spec) : new HttpClient(spec, this);
      this.clients.set(name, client);
    }
    return client;
  }
  summary() {
    return Object.values(this.config().servers).map(s => {
      const cached = this.toolCache.get(s.name);
      return { name: s.name, type: s.type, target: s.type === 'builtin' ? `${s.name} (built in)` : s.url || [s.command, ...(s.args || [])].join(' ').slice(0, 160), enabled: s.enabled !== false, note: s.note || null,
        signedIn: !!s.auth?.accessToken, status: s.enabled === false ? 'off' : cached?.error ? (cached.auth ? 'needs-login' : 'error') : cached ? 'connected' : 'not checked',
        error: cached?.error || null, tools: cached?.tools?.length || 0 };
    });
  }
  // Tools of every enabled server (cached for a minute; failures are cached briefly too so one dead server cannot stall a chat).
  async tools() {
    const servers = Object.values(this.config().servers).filter(s => s.enabled !== false);
    const lists = await Promise.all(servers.map(s => this.serverTools(s.name)));
    return lists.flat();
  }
  async serverTools(name, force = false) {
    const cached = this.toolCache.get(name);
    if (!force && cached && Date.now() - cached.at < (cached.error ? 20000 : 60000)) return cached.tools || [];
    try {
      const spec = this.config().servers[name];
      if (spec?.type === 'builtin') {
        // Built-in Figma: check the token once, then offer its tools under the same mcp_figma_* names.
        const me = await new FigmaApi(spec.token, this.fetch).me();
        const tools = FIGMA_TOOLS.map(t => ({ name: toolName(name, t.name), original: t.name, server: name, description: `[Figma] ${t.description}`, inputSchema: t.inputSchema }));
        this.toolCache.set(name, { at: Date.now(), tools, account: me.handle || me.email });
        return tools;
      }
      const result = { tools: [] }; const cursors = new Set(); let cursor;
      do {
        const page = await withTimeout(this.client(name).request('tools/list', cursor ? { cursor } : {}, 20000), 25000);
        result.tools.push(...(page?.tools || []));
        cursor = page?.nextCursor;
        check(!cursor || !cursors.has(cursor), 'MCP returned a repeated tools cursor');
        if (cursor) cursors.add(cursor);
        check(cursors.size <= 100, 'Too many MCP tool pages');
      } while (cursor);
      const tools = (result?.tools || []).map(t => {
        const schema = JSON.parse(JSON.stringify(t.inputSchema || { type: 'object', properties: {} })); delete schema.$schema;
        const hint = isStudioScriptRead(t.name, schema) ? `${SCRIPT_READ_RANGE_RULE} ` : '';
        return { name: toolName(name, t.name), original: t.name, server: name, description: `[${name}] ${hint}${String(t.description || '').slice(0, 1200)}`, inputSchema: schema };
      });
      this.toolCache.set(name, { at: Date.now(), tools });
      return tools;
    } catch (error) {
      this.toolCache.set(name, { at: Date.now(), tools: [], error: error.message, auth: error.name === 'AuthNeeded' });
      return [];
    }
  }
  async test(name) { await this.serverTools(name, true); return this.summary().find(s => s.name === name); }
  // Calls one tool; returns { text, images } like the Roblox Studio client.
  async call(server, tool, args) {
    const spec = this.config().servers[server];
    if (spec?.type === 'builtin') return runFigmaTool(new FigmaApi(spec.token, this.fetch), tool, args);
    const schema = this.toolCache.get(server)?.tools?.find(entry => entry.original === tool)?.inputSchema;
    if (isStudioScriptRead(tool, schema)) args = normalizeStudioToolArgs(tool, args);
    const result = await this.client(server).request('tools/call', { name: tool, arguments: args || {} });
    const images = []; const parts = [];
    for (const c of result?.content || []) {
      if (c.type === 'text') parts.push(c.text);
      else if (c.type === 'image' && typeof c.data === 'string') { images.push({ mimeType: c.mimeType || 'image/png', data: c.data }); parts.push('[image attached]'); }
      else if (c.type === 'resource' && c.resource?.text) parts.push(c.resource.text);
      else parts.push(`[${c.type}]`);
    }
    const text = parts.join('\n') || JSON.stringify(result?.structuredContent ?? '');
    if (result?.isError) throw new Error(text || 'MCP tool failed');
    return { text, images };
  }

  // OAuth
  redirectUri() { return `${this.redirectBase || this.app.url || 'http://127.0.0.1:38471'}/oauth/callback`; }
  async login(name) {
    const spec = this.config().servers[name]; check(spec?.type === 'http', 'Sign in is for URL servers');
    const resource = spec.url;
    // 1 Protected resource metadata (from the 401 header, else the well-known path) -> authorization server.
    let metadataUrl = null;
    try {
      const probe = await this.fetch(resource, { method: 'POST', headers: { 'content-type': 'application/json', accept: 'application/json, text/event-stream' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: CLIENT } }), signal: AbortSignal.timeout(20000) });
      const header = probe.headers.get('www-authenticate') || '';
      metadataUrl = /resource_metadata="([^"]+)"/.exec(header)?.[1] || null;
      if (probe.ok) return { signedIn: true, message: 'This server does not need a sign-in.' };
    } catch { /* fall back to the well-known path */ }
    const origin = new URL(resource).origin;
    const prm = await this.json(metadataUrl || `${origin}/.well-known/oauth-protected-resource${new URL(resource).pathname}`)
      .catch(() => this.json(`${origin}/.well-known/oauth-protected-resource`)).catch(() => ({ authorization_servers: [origin] }));
    const issuer = (prm.authorization_servers || [origin])[0];
    const as = await this.json(wellKnown(issuer, 'oauth-authorization-server')).catch(() => this.json(wellKnown(issuer, 'openid-configuration')));
    check(as.authorization_endpoint && as.token_endpoint, 'The server did not publish OAuth endpoints');
    // 2 Client: dynamic registration (kept and reused), or a client id the user configured.
    let { clientId, clientSecret } = spec.auth || {};
    if (spec.clientId) { clientId = spec.clientId; clientSecret = spec.clientSecret; }
    if (!clientId || spec.auth?.redirectUri !== this.redirectUri()) {
      check(as.registration_endpoint, 'This server does not allow automatic app registration; add "clientId" to its config.');
      const registered = await this.json(as.registration_endpoint, { method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ client_name: 'ProNesiaCLI (Roblox Studio)', redirect_uris: [this.redirectUri()], grant_types: ['authorization_code', 'refresh_token'],
          response_types: ['code'], token_endpoint_auth_method: 'none', ...(prm.scopes_supported ? { scope: prm.scopes_supported.join(' ') } : {}) }) });
      clientId = registered.client_id; clientSecret = registered.client_secret;
      check(clientId, 'Registration returned no client id');
    }
    // 3 Authorization code + PKCE in the browser.
    const verifier = crypto.randomBytes(48).toString('base64url');
    const challenge = crypto.createHash('sha256').update(verifier).digest('base64url');
    const state = crypto.randomBytes(24).toString('base64url');
    const url = new URL(as.authorization_endpoint);
    url.searchParams.set('response_type', 'code'); url.searchParams.set('client_id', clientId);
    url.searchParams.set('redirect_uri', this.redirectUri()); url.searchParams.set('code_challenge', challenge);
    url.searchParams.set('code_challenge_method', 'S256'); url.searchParams.set('state', state); url.searchParams.set('resource', resource);
    const scopes = spec.scope || (prm.scopes_supported || []).join(' ');
    if (scopes) url.searchParams.set('scope', scopes);
    this.logins.set(state, { name, verifier, clientId, clientSecret, tokenEndpoint: as.token_endpoint, resource, at: Date.now() });
    for (const [key, login] of this.logins) if (Date.now() - login.at > 15 * 60000) this.logins.delete(key);
    this.openBrowser(url.toString());
    return { url: url.toString(), message: 'Finish signing in in the browser that just opened.' };
  }
  async callback(query) {
    const login = this.logins.get(query.state || ''); check(login, 'Sign-in expired or unknown. Start it again from the MCP servers list.');
    this.logins.delete(query.state);
    check(!query.error, `Sign-in refused: ${query.error_description || query.error}`);
    check(query.code, 'No authorization code');
    const tokens = await this.token(login, { grant_type: 'authorization_code', code: query.code, redirect_uri: this.redirectUri(), code_verifier: login.verifier });
    this.setAuth(login.name, { ...tokens, clientId: login.clientId, clientSecret: login.clientSecret, tokenEndpoint: login.tokenEndpoint, resource: login.resource, redirectUri: this.redirectUri() });
    this.reset(login.name);
    await this.serverTools(login.name, true);
    this.app.wake?.(true);
    return login.name;
  }
  async token(login, params) {
    const body = new URLSearchParams({ ...params, client_id: login.clientId, resource: login.resource });
    if (login.clientSecret) body.set('client_secret', login.clientSecret);
    const result = await this.json(login.tokenEndpoint, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json' }, body: body.toString() });
    check(result.access_token, 'No access token returned');
    return { accessToken: result.access_token, refreshToken: result.refresh_token || params.refresh_token || null,
      expiresAt: result.expires_in ? Date.now() + Number(result.expires_in) * 1000 : null };
  }
  async refreshIfNeeded(name) { const auth = this.auth(name); if (auth?.expiresAt && auth.refreshToken && Date.now() > auth.expiresAt - 60000) await this.refresh(name); }
  async refresh(name) {
    const auth = this.auth(name);
    if (!auth?.refreshToken || !auth.tokenEndpoint) return false;
    try {
      const tokens = await this.token(auth, { grant_type: 'refresh_token', refresh_token: auth.refreshToken });
      this.setAuth(name, { ...auth, ...tokens }); return true;
    } catch { this.setAuth(name, { ...auth, accessToken: null }); return false; }
  }
  signOut(name) { this.setAuth(name, undefined); this.reset(name); return { servers: this.summary() }; }
  async json(url, init = {}) {
    const response = await this.fetch(url, { ...init, signal: AbortSignal.timeout(20000) });
    const text = await response.text();
    if (!response.ok) throw new Error(`${response.status} from ${new URL(url).host}: ${text.slice(0, 200)}`);
    return JSON.parse(text);
  }
}
function wellKnown(issuer, kind) {
  const url = new URL(issuer);
  const suffix = url.pathname.replace(/\/$/, '');
  return `${url.origin}/.well-known/${kind}${suffix}`;
}
function withTimeout(promise, ms) {
  return Promise.race([promise, new Promise((_, reject) => setTimeout(() => reject(new Error('MCP server did not answer in time')), ms).unref())]);
}

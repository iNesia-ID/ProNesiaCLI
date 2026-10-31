import { check } from './store.mjs';

export const CATALOG = [
  { id: 'openai', name: 'OpenAI', protocol: 'openai', baseUrl: 'https://api.openai.com/v1', needsKey: true, keyUrl: 'https://platform.openai.com/api-keys' },
  { id: 'anthropic', name: 'Anthropic (Claude)', protocol: 'anthropic', baseUrl: 'https://api.anthropic.com/v1', needsKey: true, keyUrl: 'https://console.anthropic.com/settings/keys' },
  { id: 'gemini', name: 'Google Gemini', protocol: 'openai', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', needsKey: true, keyUrl: 'https://aistudio.google.com/apikey' },
  { id: 'openrouter', name: 'OpenRouter', protocol: 'openai', baseUrl: 'https://openrouter.ai/api/v1', needsKey: true, keyUrl: 'https://openrouter.ai/keys' },
  { id: 'groq', name: 'Groq', protocol: 'openai', baseUrl: 'https://api.groq.com/openai/v1', needsKey: true, keyUrl: 'https://console.groq.com/keys' },
  { id: 'deepseek', name: 'DeepSeek', protocol: 'openai', baseUrl: 'https://api.deepseek.com/v1', needsKey: true, keyUrl: 'https://platform.deepseek.com/api_keys' },
  { id: 'mistral', name: 'Mistral', protocol: 'openai', baseUrl: 'https://api.mistral.ai/v1', needsKey: true, keyUrl: 'https://console.mistral.ai/api-keys' },
  { id: 'xai', name: 'xAI (Grok)', protocol: 'openai', baseUrl: 'https://api.x.ai/v1', needsKey: true, keyUrl: 'https://console.x.ai' },
  // 9Router: local AI gateway (OpenAI-compatible /v1) that routes to Claude Code, Codex, Gemini and other subscriptions.
  // Models are prefixed by provider (e.g. cc/claude-..., cx/gpt-..., gc/gemini-...) or a combo name from its dashboard.
  { id: '9router', name: '9Router (local gateway)', protocol: 'openai', baseUrl: 'http://127.0.0.1:20128/v1', needsKey: false, keyUrl: 'http://localhost:20128/dashboard' },
  { id: 'ollama', name: 'Ollama (local)', protocol: 'openai', baseUrl: 'http://127.0.0.1:11434/v1', needsKey: false },
  { id: 'lmstudio', name: 'LM Studio (local)', protocol: 'openai', baseUrl: 'http://127.0.0.1:1234/v1', needsKey: false },
  { id: 'custom', name: 'Custom (OpenAI-compatible)', protocol: 'openai', baseUrl: '', needsKey: false, editableUrl: true },
];
export const findProvider = id => CATALOG.find(p => p.id === id);

function endpoint(provider, config, suffix) {
  const base = (config.baseUrl || provider.baseUrl || '').replace(/\/+$/, '');
  check(/^https?:\/\/[^\s]+$/.test(base), `Set a base URL for ${provider.name}`);
  return base + suffix;
}
function headers(provider, config) {
  const key = config.apiKey || '';
  if (provider.needsKey) check(key, `Add an API key for ${provider.name} first`);
  if (provider.protocol === 'anthropic') return { 'content-type': 'application/json', 'x-api-key': key, 'anthropic-version': '2023-06-01' };
  const result = { 'content-type': 'application/json' };
  if (key) result.authorization = `Bearer ${key}`;
  if (provider.id === 'openrouter') { result['HTTP-Referer'] = 'https://github.com/pronesia/cli'; result['X-Title'] = 'ProNesiaCLI'; }
  return result;
}
async function failure(response) {
  let detail = '';
  try { const body = await response.text(); detail = (JSON.parse(body).error?.message) || body; } catch { /* keep status */ }
  return new Error(`${response.status} ${String(detail).slice(0, 400) || response.statusText}`);
}

export async function listModels(provider, config, fetchImpl = fetch) {
  const response = await fetchImpl(endpoint(provider, config, '/models'), { headers: headers(provider, config), signal: AbortSignal.timeout(20000) });
  if (!response.ok) throw await failure(response);
  const body = await response.json();
  const rows = Array.isArray(body.data) ? body.data : Array.isArray(body.models) ? body.models : [];
  const ids = rows.map(m => String(m.id || m.name || '').replace(/^models\//, '')).filter(Boolean);
  return [...new Set(ids)].sort((a, b) => a.localeCompare(b)).slice(0, 2000);
}

// Neutral message format used by the agent:
//  { role: 'user', content }, { role: 'assistant', content, toolCalls: [{ id, name, args }] },
//  { role: 'tool', toolCallId, name, content }
function cleanSchema(schema, strict) {
  if (strict) return schema;
  return JSON.parse(JSON.stringify(schema, (key, value) => key === 'additionalProperties' || key === '$schema' ? undefined : value));
}
// Providers whose Chat Completions API reads PDF files ({ type: 'file' } parts).
export const PDF_PROVIDERS = ['anthropic', 'openai', 'openrouter'];
function openAIUser(m, providerId) {
  const images = (m.images || []).filter(i => i.data);
  const docs = (m.docs || []).filter(d => d.data);
  if (!images.length && !docs.length) return { role: 'user', content: m.content };
  const parts = [{ type: 'text', text: m.content }];
  for (const i of images) parts.push({ type: 'image_url', image_url: { url: `data:${i.mimeType};base64,${i.data}` } });
  for (const d of docs) {
    if (PDF_PROVIDERS.includes(providerId)) parts.push({ type: 'file', file: { filename: d.name || 'document.pdf', file_data: `data:application/pdf;base64,${d.data}` } });
    else parts[0].text += `\n(PDF "${d.name}" could not be shown: this provider cannot read PDFs. Ask the user to paste the text or attach page images.)`;
  }
  return { role: 'user', content: parts };
}
function toOpenAI(system, messages, providerId) {
  const out = [{ role: 'system', content: system }];
  let pendingImages = [];
  const flushImages = () => {
    if (!pendingImages.length) return;
    // Tool messages cannot carry images in Chat Completions: show them in a user message right after the tool results.
    out.push({ role: 'user', content: [{ type: 'text', text: 'Screenshot returned by the tool above:' },
      ...pendingImages.map(i => ({ type: 'image_url', image_url: { url: `data:${i.mimeType};base64,${i.data}` } }))] });
    pendingImages = [];
  };
  for (const m of messages) {
    if (m.role !== 'tool') flushImages();
    if (m.role === 'user') out.push(openAIUser(m, providerId));
    else if (m.role === 'assistant') {
      const row = { role: 'assistant', content: m.content || '' };
      if (m.toolCalls?.length) row.tool_calls = m.toolCalls.map(c => ({ id: c.id, type: 'function', function: { name: c.name, arguments: JSON.stringify(c.args || {}) } }));
      out.push(row);
    } else if (m.role === 'tool') {
      out.push({ role: 'tool', tool_call_id: m.toolCallId, content: m.content });
      if (m.images?.length) pendingImages.push(...m.images.filter(i => i.data));
    }
  }
  flushImages();
  return out;
}
// Prompt caching: system prompt, tool list and the conversation so far are marked cacheable, so each step of an
// Cache hits may reduce input cost; actual pricing depends on the provider and model.
export function anthropicBody({ model, system, maxTokens, messages, tools, thinking = null }) {
  const cache = { type: 'ephemeral' };
  const wireTools = tools.map(t => ({ name: t.name, description: t.description, input_schema: t.inputSchema }));
  if (wireTools.length) wireTools[wireTools.length - 1] = { ...wireTools.at(-1), cache_control: cache };
  const wireMessages = toAnthropic(messages, !!thinking);
  const last = wireMessages.at(-1);
  if (last && Array.isArray(last.content) && last.content.length) last.content[last.content.length - 1] = { ...last.content.at(-1), cache_control: cache };
  const body = { model, max_tokens: maxTokens, stream: true, system: [{ type: 'text', text: system, cache_control: cache }], messages: wireMessages, tools: wireTools };
  if (thinking) Object.assign(body, thinking);
  return body;
}
function toAnthropic(messages, withThinking = false) {
  const out = [];
  for (const m of messages) {
    if (m.role === 'user') {
      // Images and PDFs first, then the text (Anthropic's recommended order).
      const content = [];
      for (const i of (m.images || []).filter(i => i.data)) content.push({ type: 'image', source: { type: 'base64', media_type: i.mimeType, data: i.data } });
      for (const d of (m.docs || []).filter(d => d.data)) content.push({ type: 'document', source: { type: 'base64', media_type: 'application/pdf', data: d.data }, title: String(d.name || 'document.pdf').slice(0, 200) });
      content.push({ type: 'text', text: m.content });
      out.push({ role: 'user', content });
    }
    else if (m.role === 'assistant') {
      const content = [];
      // Thinking blocks go back unchanged (with their signature) so the model can continue its reasoning after tools.
      if (withThinking) for (const t of m.thinking || []) content.push(t);
      if (m.content) content.push({ type: 'text', text: m.content });
      for (const c of m.toolCalls || []) content.push({ type: 'tool_use', id: c.id, name: c.name, input: c.args || {} });
      if (content.length) out.push({ role: 'assistant', content });
    } else if (m.role === 'tool') {
      const images = (m.images || []).filter(i => i.data).map(i => ({ type: 'image', source: { type: 'base64', media_type: i.mimeType, data: i.data } }));
      const block = { type: 'tool_result', tool_use_id: m.toolCallId, content: images.length ? [{ type: 'text', text: m.content }, ...images] : m.content };
      const last = out.at(-1);
      if (last?.role === 'user' && last.content.every(b => b.type === 'tool_result')) last.content.push(block);
      else out.push({ role: 'user', content: [block] });
    }
  }
  return out;
}

async function* sse(response, signal) {
  const reader = response.body.getReader(); const decoder = new TextDecoder(); let buffer = '';
  while (true) {
    if (signal?.aborted) { try { await reader.cancel(); } catch { /* ignore */ } return; }
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let index;
    while ((index = buffer.search(/\r?\n\r?\n/)) !== -1) {
      const chunk = buffer.slice(0, index); buffer = buffer.slice(index).replace(/^\r?\n\r?\n/, '');
      const data = chunk.split(/\r?\n/).filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n');
      if (data && data !== '[DONE]') { try { yield JSON.parse(data); } catch { /* skip keep-alives */ } }
    }
  }
}

// Reasoning effort ("off" | "low" | "medium" | "high") and output budget. Large builds need long tool calls: a
// small output limit cuts the code off, and without reasoning the model writes the build without planning it.
export const EFFORTS = ['off', 'low', 'medium', 'high'];
// Max output per step: "default" = the provider's own default (Anthropic requires a number: 8192), or 32k/64k/128k.
export const OUTPUTS = { default: 0, '32k': 32000, '64k': 64000, '128k': 128000 };
const THINKING_BUDGET = { low: 4000, medium: 10000, high: 24000 };
const ANTHROPIC_DEFAULT = 8192;
// Request options a provider/model rejected are remembered, so later turns go straight to what works.
// The key includes the chosen effort and output size, so changing a setting is tried fresh on the very next step.
const accepted = new Map();
const RETRYABLE = /thinking|budget|reasoning|effort|max_tokens|max_completion_tokens|max_output|output_config|exceed|too (large|many|big)|maximum|greater than|less than or equal|unsupported|not support|unknown|unrecognized|extra/i;
const MEDIA_ERROR = /image|vision|multimodal|pdf|document/i;

// Requested limit first, then smaller ones the model may accept.
function limits(output) {
  const wanted = OUTPUTS[output] ?? OUTPUTS['32k'];
  const list = [wanted];
  for (const smaller of [64000, 32000]) if (wanted > smaller) list.push(smaller);
  return list;
}
function anthropicVariants(effort, output) {
  const budget = THINKING_BUDGET[effort];
  const list = [];
  for (const limit of limits(output)) {
    const maxTokens = limit || ANTHROPIC_DEFAULT;
    if (budget) {
      const enabled = { thinking: { type: 'enabled', budget_tokens: budget } };
      list.push({ maxTokens: maxTokens + budget, limit: maxTokens, thinking: enabled });
      // A model whose ceiling is exactly this size: thinking fits inside the limit.
      if (maxTokens > budget * 2) list.push({ maxTokens, limit: maxTokens - budget, thinking: enabled });
      list.push({ maxTokens, limit: maxTokens, thinking: { thinking: { type: 'adaptive' }, output_config: { effort } } });
    }
    list.push({ maxTokens, limit: maxTokens, thinking: null });
  }
  if (!list.some(v => v.maxTokens === ANTHROPIC_DEFAULT && !v.thinking)) list.push({ maxTokens: ANTHROPIC_DEFAULT, limit: ANTHROPIC_DEFAULT, thinking: null });
  return list;
}
function openAIVariants(provider, effort, output) {
  const reasoning = effort && effort !== 'off' ? { reasoning_effort: effort } : null;
  const list = [];
  for (const limit of limits(output)) {
    const cap = !limit ? {} : provider.id === 'openai' ? { max_completion_tokens: limit } : { max_tokens: limit };
    if (reasoning) list.push({ body: { ...cap, ...reasoning }, limit });
    list.push({ body: { ...cap }, limit });
  }
  if (reasoning) list.push({ body: { ...reasoning }, limit: 0 });
  list.push({ body: {}, limit: 0 });
  return list;
}

// Streams one model turn. onText(delta) is called as text arrives.
// Returns { content, toolCalls, stop, usage, thinking, limit } — limit = the output size the provider accepted (0 = its default).
export async function streamTurn({ provider, config, model, system, messages, tools, onText, onThinking, signal, fetchImpl = fetch, effort = 'medium', output = '32k', cacheKey }) {
  check(model, 'Choose a model first');
  const key = `${provider.id}|${model}|${effort}|${output}`;
  const variants = provider.protocol === 'anthropic' ? anthropicVariants(effort, output) : openAIVariants(provider, effort, output);
  for (let index = accepted.get(key) || 0; index < variants.length; index++) {
    const variant = variants[index];
    let response;
    if (provider.protocol === 'anthropic') {
      response = await fetchImpl(endpoint(provider, config, '/messages'), { method: 'POST', headers: headers(provider, config), signal,
        body: JSON.stringify(anthropicBody({ model, system, maxTokens: variant.maxTokens, messages, tools, thinking: variant.thinking })) });
    } else {
      const body = { model, stream: true, messages: toOpenAI(system, messages, provider.id), ...variant.body };
      if (tools.length) body.tools = tools.map(t => ({ type: 'function', function: { name: t.name, description: t.description, parameters: cleanSchema(t.inputSchema, false) } }));
      if (['openai', 'deepseek', 'openrouter'].includes(provider.id)) body.stream_options = { include_usage: true };
      // Routes requests of one chat to the same cache (OpenAI); the prefix itself is kept stable by the agent.
      if (provider.id === 'openai' && cacheKey) body.prompt_cache_key = cacheKey;
      response = await fetchImpl(endpoint(provider, config, '/chat/completions'), { method: 'POST', headers: headers(provider, config), signal, body: JSON.stringify(body) });
    }
    if (!response.ok) {
      const error = await failure(response);
      if ([400, 404, 413, 422].includes(response.status) && index < variants.length - 1 && RETRYABLE.test(error.message) && !MEDIA_ERROR.test(error.message)) continue;
      throw error;
    }
    accepted.set(key, index);
    const turn = provider.protocol === 'anthropic' ? await readAnthropic(response, signal, onText, onThinking) : await readOpenAI(response, signal, onText, onThinking);
    return { ...turn, limit: variant.limit, thinkingUsed: !!(variant.thinking || variant.body?.reasoning_effort) };
  }
  throw new Error('The provider rejected every request format');
}

async function readAnthropic(response, signal, onText, onThinking) {
  let content = ''; const blocks = new Map(); let stop = null; const usage = {};
  for await (const event of sse(response, signal)) {
    if (event.type === 'message_start' && event.message?.usage) Object.assign(usage, event.message.usage);
    else if (event.type === 'content_block_start') {
      const block = event.content_block || {};
      if (block.type === 'tool_use') blocks.set(event.index, { kind: 'tool', id: block.id, name: block.name, json: '' });
      else if (block.type === 'thinking') blocks.set(event.index, { kind: 'thinking', thinking: block.thinking || '', signature: block.signature || '' });
      else if (block.type === 'redacted_thinking') blocks.set(event.index, { kind: 'redacted', data: block.data });
    } else if (event.type === 'content_block_delta') {
      const b = blocks.get(event.index);
      if (event.delta?.type === 'text_delta') { content += event.delta.text; onText?.(event.delta.text); }
      else if (event.delta?.type === 'input_json_delta') { if (b) b.json += event.delta.partial_json; }
      else if (event.delta?.type === 'thinking_delta') { if (b) b.thinking += event.delta.thinking; onThinking?.(); }
      else if (event.delta?.type === 'signature_delta') { if (b) b.signature = event.delta.signature; }
    } else if (event.type === 'message_delta') { stop = event.delta?.stop_reason || stop; if (event.usage) Object.assign(usage, event.usage); }
    else if (event.type === 'error') throw new Error(event.error?.message || 'Provider stream error');
  }
  const ordered = [...blocks.entries()].sort((a, b) => a[0] - b[0]).map(e => e[1]);
  const toolCalls = ordered.filter(b => b.kind === 'tool').map(b => ({ id: b.id, name: b.name, args: parseArgs(b.json) }));
  const thinking = ordered.filter(b => b.kind === 'thinking' || b.kind === 'redacted')
    .map(b => b.kind === 'thinking' ? { type: 'thinking', thinking: b.thinking, signature: b.signature } : { type: 'redacted_thinking', data: b.data });
  return { content, toolCalls, stop, usage, thinking };
}

async function readOpenAI(response, signal, onText, onThinking) {
  let content = ''; const calls = []; let stop = null; let usage = null;
  for await (const event of sse(response, signal)) {
    if (event.error) throw new Error(event.error.message || 'Provider stream error');
    if (event.usage) usage = event.usage;
    else if (event.x_groq?.usage) usage = event.x_groq.usage;
    const choice = event.choices?.[0]; if (!choice) continue;
    const delta = choice.delta || choice.message || {};
    if (typeof delta.content === 'string' && delta.content) { content += delta.content; onText?.(delta.content); }
    if (delta.reasoning_content || delta.reasoning) onThinking?.();
    for (const part of delta.tool_calls || []) {
      const index = part.index ?? calls.length;
      calls[index] ||= { id: '', name: '', json: '' };
      if (part.id) calls[index].id = part.id;
      if (part.function?.name) calls[index].name += part.function.name;
      if (part.function?.arguments) calls[index].json += part.function.arguments;
    }
    if (choice.finish_reason) stop = choice.finish_reason;
  }
  const toolCalls = calls.filter(Boolean).map((c, i) => ({ id: c.id || `call_${Date.now()}_${i}`, name: c.name, args: parseArgs(c.json) }));
  return { content, toolCalls, stop, usage, thinking: [] };
}
function parseArgs(json) {
  if (!json || !json.trim()) return {};
  try { const value = JSON.parse(json); return value && typeof value === 'object' ? value : {}; } catch { return { _invalidJson: json.slice(0, 2000) }; }
}

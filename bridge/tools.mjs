import { pluginReference, hostedExample } from './plugins.mjs';
// tools.mjs
// Katalog tool AI/MCP dan normalisasi argumen sebelum dispatch ke Studio.
// Tandai efek baca/tulis dengan benar; hasil pending tidak boleh disebut sudah diterapkan.

import { check, text, safeId, id, docName, MAIN_DOC, DOC_MAX } from './store.mjs';
import { withBuildKit, inspectCode } from './buildkit.mjs';
import { parseDoc, checkDoc, imageRefs, attachmentIdOf, resolveImages, installCode, pullCode, LIST_CODE, listExamples, readExample, assetMap, saveAssetMap, looseJSON } from './rbxui.mjs';
import { KINDS, COLORS } from './flow.mjs';
import { drawOnBoard, getBoard, listBoards, compactBoard } from './boards.mjs';
import { agentMemory, rememberWork } from './agent-context.mjs';

export const SAVE_SKILL_RULE = 'Skills: when the user asks to create/add/save a skill or reusable instructions (buat/tambah/simpan skill), call save_skill (name, one-sentence description of when to use it, full Markdown instructions). To change a custom skill pass its id. Never edit built-in or GitHub skills.';
const str = description => ({ type: 'string', description });
export function cleanTasks(list) {
  check(Array.isArray(list) && list.length > 0 && list.length <= 30, 'tasks must be a list of 1-30 items');
  return list.map(t => ({ title: text(String(t?.title ?? ''), 200).trim() || 'Task', status: ['pending', 'active', 'done'].includes(t?.status) ? t.status : 'pending' }));
}
function tool(name, description, properties = {}, required = []) {
  return { name, description, inputSchema: { type: 'object', properties, required, additionalProperties: false },
    annotations: { readOnlyHint: !['manage_hosted_plugin', 'save_custom_plugin', 'run_custom_plugin', 'draw_flow', 'propose_change', 'save_checkpoint', 'remember_work', 'run_luau', 'save_skill', 'ui_install', 'anim_build', 'anim_nesia'].includes(name) } };
}
export const TOOLS = [
  tool('hosted_plugin_example', 'Read a complete offline plugin package with two modules, a dock panel, persistent settings, selection handling and Undo. Reference example, not proof of live execution.'),
  tool('list_hosted_plugins', 'List installed offline Studio plugins, versions, enabled/running state and recent lifecycle/event logs. These live in Studio settings, not the bridge project folder.'),
  tool('read_hosted_plugin', 'Export an installed hosted plugin package including all Luau modules before updating it.', { id: str('Package id') }, ['id']),
  tool('manage_hosted_plugin', 'Install or manage a complete offline Studio plugin hosted by Nesia. Read custom_plugin_reference first. Install validates and compiles all modules without executing. For NEW packages omit expectedVersion or pass 0. For updates read the installed package, pass its current expectedVersion and increase package.version. operation refresh reloads the Studio library without a restart; it does not resolve conflicting edits automatically. Open starts the plugin and may modify Studio. Removing deletes package/settings; export first if a backup is needed.', {
    operation: { type: 'string', enum: ['install', 'open', 'stop', 'toggle', 'rollback', 'remove', 'refresh'] },
    package: str('Install only: JSON text {format:"nesia-plugin-v1",id,name,description,version,entry,files:{main:"return function(ctx) ... end"}}'),
    id: str('Installed package id for non-install operations'), expectedVersion: { type: 'integer', minimum: 0, description: 'Existing installed version for updates; omit or 0 for a new package. Not the new package version.' }, enabled: { type: 'boolean' }
  }, ['operation']),
  tool('custom_plugin_reference', 'Read the custom command SDK, constraints, examples and verification workflow. Read before creating plugins.'),
  tool('check_custom_plugin', 'Compile a saved command with its SDK in connected Studio without executing it. Does not verify API availability or behavior.', { id: str('Saved plugin id') }, ['id']),
  tool('list_custom_plugins', 'List project custom Luau commands, including code, enabled state and version.'),
  tool('save_custom_plugin', 'Create or update a reusable Luau command in Custom Plugins. Saving does not execute code. Commands run in Studio edit mode with ordinary Studio permissions, not a sandbox. Use finite commands, not persistent event listeners. For updates read the existing version first.', { id: str('Existing plugin id'), name: str('Title'), description: str('Purpose'), code: str('Complete Luau command'), expectedVersion: { type: 'integer' } }, ['name', 'code']),
  tool('run_custom_plugin', 'Execute an enabled custom command in Studio. May modify the place; recorded through the existing Undo mechanism.', { id: str('Plugin id') }, ['id']),
  tool('project_tree', 'Read a bounded Studio tree. Omit path for the top services. path is an array of exact instance names, e.g. ["ServerScriptService","Main"]; reuse returned paths.', { path: { type: 'array', items: str('Name') }, depth: { type: 'integer', minimum: 1, maximum: 4 } }),
  tool('search_scripts', 'Search script names and source text without reading every script into context.', { query: str('Required. Literal text to find, e.g. "RemoteEvent"') }, ['query']),
  tool('read_script', 'Read up to 200 lines of a script. path is an array of exact instance names from project_tree/search_scripts, e.g. ["ServerScriptService","Main"].', { path: { type: 'array', items: str('Name') }, startLine: { type: 'integer', minimum: 1 }, lineCount: { type: 'integer', minimum: 1, maximum: 200 } }, ['path']),
  tool('get_selection', 'Read currently selected Studio instances.'),
  tool('get_context', 'Read project documentation, checkpoint, recent work, flow, skill index or recent changes.', {
    section: { type: 'string', enum: ['document', 'checkpoint', 'work', 'flow', 'skills', 'changes'] },
    query: { ...str('Optional keyword to search older saved work (section: work)'), maxLength: 180 },
  }, ['section']),
  tool('list_docs', 'List the project markdown documents (document.md is the main one; others were added by the user).'),
  tool('read_doc', 'Read one project markdown document by name, e.g. "design.md". Read only documents relevant to the task.', { name: str('Document name from list_docs') }, ['name']),
  tool('read_attachment', 'Read lines of a text/code file the user attached (id from the <attached_file> tag or the attachment list). Use it for the parts that were cut off from the message.', { id: str('Attachment id'), startLine: { type: 'integer', minimum: 1 }, lineCount: { type: 'integer', minimum: 1, maximum: 600 } }, ['id']),
  tool('read_skill', 'Load full instructions of one enabled skill only when relevant.', { id: str('Enabled skill id') }, ['id']),
  tool('search_roblox_docs', 'Search the official Roblox documentation (create.roblox.com/docs: guides and the engine API reference) and the Roblox DevForum. Returns titles with what to pass to read_roblox_doc. For a known API name call read_roblox_doc directly.', {
    query: str('Words to search for, e.g. "tween a model", "DataStore budget", "ProximityPrompt"'),
    source: { type: 'string', enum: ['all', 'docs', 'devforum'], description: 'all (default), docs (official only) or devforum (community topics)' },
  }, ['query']),
  tool('read_roblox_doc', 'Read official Roblox documentation: an engine API name (TweenService, TweenService:Create, Players.PlayerAdded, BasePart.Anchored, Enum.Material, CFrame.new, task.wait), a create.roblox.com/docs page URL or path (e.g. "scripting/events"), or a devforum.roblox.com topic URL. Only these Roblox sites can be read.', {
    target: str('API name, docs URL/path, or DevForum topic URL'),
  }, ['target']),
  tool('read_skill_file', 'Read a UTF-8 reference or supporting file from an enabled skill, downloaded on demand from its pinned GitHub commit. Never executes scripts.', { id: str('Enabled skill id'), path: str('Relative file path inside this skill folder') }, ['id', 'path']),
  tool('save_skill', [
    'Create or update a custom skill for this project (shown in the Skills tab, enabled, and usable through read_skill from then on).',
    'Use it whenever the user asks to make, add, save, write or teach a skill / reusable instructions / "buat skill", "tambah skill", "simpan sebagai skill".',
    'Write it like a senior engineer writing a playbook: description = one sentence saying WHEN to use it; instructions = Markdown with goals, rules, step-by-step procedure, Luau examples and pitfalls.',
    'Pass id (from get_context "skills") only to update a custom skill you or the user made earlier; built-in and GitHub skills cannot be changed.',
  ].join(' '), {
    name: str('Short title, e.g. "Pet follow system"'),
    description: str('One sentence: when the AI should load this skill'),
    instructions: str('Full Markdown body of SKILL.md (no front matter needed)'),
    id: str('Optional: id of an existing custom skill to update'),
  }, ['name', 'description', 'instructions']),
  tool('propose_change', 'Stage a script update, new instance, or document.md update for user review. Does not apply it. Read original content first and provide complete expectedSource for conflict detection.', {
    kind: { type: 'string', enum: ['update_script', 'create_instance', 'update_document'] },
    path: { type: 'array', items: str('Exact name') }, parent: { type: 'array', items: str('Exact name') },
    docName: str('update_document only: target document (default document.md). Use expectedSource "" to create a new one.'),
    name: str('New instance name'), className: str('Allowed Roblox class'), source: str('Full proposed script source'),
    expectedSource: str('Full original script source; prevents overwriting concurrent edits'), reason: str('Explain change'),
  }, ['kind', 'reason']),
  tool('update_tasks', 'Show the user a live task checklist for the current job and keep it updated. Call it once with every task (status "pending") before you start, then again with the full list whenever a task starts ("active") or finishes ("done"). Use it for builds from a reference image and for any job with 3 or more stages; one task per part or stage, short titles in the user\'s language.', {
    tasks: { type: 'array', maxItems: 30, items: { type: 'object', properties: { title: str('Short task title, e.g. "Pondasi & tiang"'), status: { type: 'string', enum: ['pending', 'active', 'done'] } }, required: ['title', 'status'] } },
  }, ['tasks']),
  tool('draw_flow', [
    'Draw a professional flowchart / game-design diagram directly on the Flow tab of the plugin (applied immediately; the user can undo there).',
    'Use it whenever the user asks for a flow, flowchart, alur, diagram, game loop, player journey, UI/screen flow, state machine, client-server sequence or system architecture. Do not draw diagrams as text instead.',
    'Design like a senior game designer: one clear start, end/exit points, decisions phrased as questions with labelled outgoing links (Yes/No), loops drawn back explicitly, lanes for actors (Player / Client / Server), data tables for stats and economy.',
    'Node kinds: start, end, process (action/step), decision, screen (UI screen), system (server system/module/service), event (RemoteEvent/signal/trigger), data (table or DataStore; rows like "Sword | 25 dmg | 100 coins"), note (annotation), lane (swimlane; put nodes in it with node.lane = lane id).',
    'Labels: short (max ~40 chars); explanations go in detail. Never give coordinates — layout is automatic. Use one board per topic (board name, created if missing).',
    'mode "replace" (default) draws the whole board; "merge" adds/updates nodes and links by id and deletes ids listed in remove. A Mermaid flowchart may be given in mermaid instead of nodes/edges.',
  ].join(' '), {
    board: str('Board name, e.g. "Core loop" or "Shop purchase". Created if it does not exist. Default: the first board.'),
    mode: { type: 'string', enum: ['replace', 'merge'] },
    direction: { type: 'string', enum: ['TB', 'LR'], description: 'TB = top to bottom (default), LR = left to right (good for swimlanes/timelines)' },
    nodes: { type: 'array', items: { type: 'object', properties: {
      id: str('Short unique id: letters, digits, _ or -'), label: str('Short text shown in the shape'), kind: { type: 'string', enum: KINDS },
      lane: str('Id of the lane node this node belongs to'), detail: str('Longer explanation shown in the inspector'),
      rows: { type: 'array', items: str('Table row; separate columns with |') }, color: { type: 'string', enum: COLORS },
      path: str('Optional linked Studio script path as a JSON array string'),
    }, required: ['id', 'label'] } },
    edges: { type: 'array', items: { type: 'object', properties: {
      from: str('Node id'), to: str('Node id'), label: str('Condition or data, e.g. Yes / No / "on touch"'),
      style: { type: 'string', enum: ['solid', 'dashed', 'dotted'], description: 'dashed = async/optional/background' },
      arrow: { type: 'string', enum: ['end', 'both', 'none'] },
    }, required: ['from', 'to'] } },
    remove: { type: 'array', items: str('Node id, link id, or "from->to"') },
    mermaid: str('Optional Mermaid flowchart source (shapes, subgraph lanes, |labels|, -.-> dashed)'),
    layout: { type: 'string', enum: ['auto', 'keep'], description: 'auto = re-arrange everything; keep = keep current positions (default for merge)' },
  }),
  tool('read_flow', 'List flow boards, or read one board (nodes and links) before editing it with draw_flow mode "merge".', { board: str('Board name or id; omit to list boards') }),
  tool('run_luau', 'Run Luau in the Studio edit DataModel and return printed output and returned values. Build models in ONE call with the Build kit (preloaded when the code uses Build.; end with return Build.finish(model) to get a quality report). Recorded as one Studio Undo step.',
    { code: str('Luau source to run') }, ['code']),
  // GUI (RbxUI Studio pipeline): screens are written as rbxui documents — JSON trees of real Roblox Instances.
  tool('ui_install', 'Build a GUI in Studio from an rbxui document (format in read_skill("roblox-ui-studio")): checks it against the Roblox API, uploads attached images, creates the ScreenGuis in StarterGui (old ones of the same name go to ServerStorage.RbxUI_Backup) and installs the RbxUINative LocalScript (auto-scale, open/close interactions, button effects). One Undo step. Image values: rbxassetid://… or attachment:<id> of an image the user attached (uploaded to Roblox automatically). After it, take a screenshot and compare with the request and the checklist.',
    { rbxui: str('The rbxui document as valid JSON text (double quotes, commas between items): {"format":"rbxui","version":1,"name":…,"screens":[ScreenGui…]} (a bare ScreenGui also works)') }, ['rbxui']),
  tool('ui_check', 'Check an rbxui document without installing it: official Roblox API (classes, properties, enum values, value types), duplicate names, and checklist rules (AnchorPoint, Scale vs Offset at the top level, text size, touch targets).',
    { rbxui: str('The rbxui document as JSON text') }, ['rbxui']),
  tool('ui_pull', 'Read existing ScreenGuis from StarterGui as one rbxui document — do this before redesigning or editing a GUI, change the JSON, then ui_install it. names omitted = the ScreenGui selected in Studio.',
    { names: { type: 'array', items: str('ScreenGui name in StarterGui') } }),
  tool('ui_list', 'List the ScreenGuis in StarterGui (instance count, whether they were made with rbxui).'),
  tool('ui_examples', 'Complete, validated example GUIs in rbxui format (shop, inventory, HUDs, daily reward, settings, loading screen, rebirth popup, codes, summon banner, crafting bench, collection index…). Omit id to list them; pass id to get one as a template to adapt (their design notes are in the roblox-ui-studio skill references).',
    { id: str('Example id from the list, e.g. "shop"') }),
  // Animation: keyframe animations for rigs (R15, R6, custom Motor6D rigs), saved like Studio's Animation Editor.
  tool('anim_nesia', 'Use the full native Nesia workspace. operation open opens the editor directly without activation. status returns native action names and enabled state. action delegates to the original action with the active Nesia selection/project; inspect status first. Does not bypass disabled actions, focus or save prompts.',
    { operation: {type:'string',enum:['open','status','action']}, action: str('Native action name returned by status'), data: str('Optional action arguments as JSON text') }, ['operation']),
  tool('anim_rig', 'Read a rig for animating: its joints (Part1 names, hierarchy, part sizes), rig type (R15/R6/Custom) and saved animations. path omitted = the rig selected in Studio. Call before anim_build.',
    { path: { type: 'array', items: str('Name'), description: 'Rig path, e.g. ["Workspace","Rig"]' } }),
  tool('anim_build', 'Create or replace a keyframe animation on a rig and save it as a KeyframeSequence in ServerStorage.RBX_ANIMSAVES.<rig> (where Studio\'s Animation Editor saves); it opens in the Animate tab to play and tweak. Rotations are degrees in CHARACTER space at each joint: X = pitch (positive swings a hanging limb forward), Y = yaw (positive turns to the character\'s left), Z = roll (positive swings a hanging limb toward the character\'s right side). position = studs offset (character space). A joint not listed in a keyframe keeps interpolating between its own keys. Read read_skill("roblox-animation") first.',
    { path: { type: 'array', items: str('Name'), description: 'Rig path; omitted = selected rig' },
      animation: { type: 'string', description: 'The animation as JSON text: { name, length (s), fps (1-240), loop (bool), priority ("Idle"|"Movement"|"Action"|"Action2"|"Action3"|"Action4"|"Core"), markers: [ { time (s), name, value (string) } ], keyframes: [ { time (s), easing ("Linear"|"Constant"|"Sine"|"Quad"|"Cubic"|"Quart"|"Quint"|"Sextic"|"Expo"|"Circ"|"Back"|"Elastic"|"Bounce"), direction ("In"|"Out"|"InOut"|"OutIn"), poses: { "<JointName>": { rotation: [x, y, z], position: [x, y, z] } } } ] }' } }, ['animation']),
  tool('inspect_build', 'Quality report of a 3D model in Studio: size in studs, part count, materials, and issues to fix (floating parts, duplicates/z-fighting, unanchored, tiny parts). Read-only.',
    { path: { type: 'array', items: str('Name') } }),
  tool('change_status', 'Check whether a staged change was applied, rejected, or failed.', { id: str('Proposal id') }, ['id']),
  tool('save_checkpoint', 'Save a concise handoff: goal, confirmed facts, pending work. Do not claim staged changes were applied.', { content: str('Handoff summary') }, ['content']),
  tool('remember_work', 'Save one brief, factual note for future sessions in this place. Reuse the exact task title to update existing work. No secrets or raw transcripts.', {
    task: { ...str('Stable task title'), maxLength: 180 },
    outcome: { ...str('What changed and was verified, or what remains uncertain'), maxLength: 320 },
    status: { type: 'string', enum: ['done', 'pending', 'blocked'] },
    next: { ...str('Remaining work or next verification, if any'), maxLength: 180 },
  }, ['task', 'outcome', 'status']),
];
// Models (especially through gateways) often send a path as "ServerScriptService/Main", "game.Workspace.Map" or a
// JSON string. Accept those and turn them into the exact array the Studio side expects.
export function normalizePath(value) {
  if (value == null) return [];
  if (typeof value === 'string') {
    const raw = value.trim();
    if (raw.startsWith('[')) { try { return normalizePath(JSON.parse(raw)); } catch { /* fall through */ } }
    if (!raw || raw === '/' || raw === '.' || /^game$/i.test(raw)) return [];
    const parts = raw.split(raw.includes('/') || raw.includes('\\') ? /[\/\\]+/ : '.').map(x => x.trim()).filter(Boolean);
    return normalizePath(parts);
  }
  if (Array.isArray(value)) {
    const parts = value.map(x => (typeof x === 'string' ? x.trim() : x)).filter(x => x !== '' && x != null);
    if (parts.length && typeof parts[0] === 'string' && /^game$/i.test(parts[0])) parts.shift();
    if (parts[0] === 'workspace') parts[0] = 'Workspace';
    if (parts[0] === 'StarterPlayerScripts' || parts[0] === 'StarterCharacterScripts') parts.unshift('StarterPlayer');
    return parts;
  }
  return value;
}
export function validatePath(value) {
  value = normalizePath(value);
  check(Array.isArray(value) && value.length >= 1 && value.length <= 30 && value.every(x => typeof x === 'string' && x.length > 0 && x.length <= 200), 'Path must be the exact instance names, e.g. ["ServerScriptService","Main"]');
  return value;
}
export function validateChange(args) {
  check(args && ['update_script', 'create_instance', 'update_document'].includes(args.kind), 'Unsupported change kind');
  const change = { id: id(), kind: args.kind, reason: text(args.reason, 2000), status: 'pending', at: new Date().toISOString() };
  if (args.kind === 'update_script' || args.kind === 'update_document') {
    if (args.kind === 'update_document') { change.docName = docName(args.docName || MAIN_DOC); change.path = ['docs', change.docName]; }
    else change.path = validatePath(args.path);
    const max = args.kind === 'update_document' ? DOC_MAX : 100000;
    change.source = text(args.source, max);
    change.expectedSource = text(args.expectedSource, max);
  } else {
    change.parent = validatePath(args.parent);
    change.name = text(args.name, 200); check(change.name.length > 0, 'Name required');
    check(['Folder', 'Model', 'Part', 'RemoteEvent', 'RemoteFunction', 'BindableEvent', 'BindableFunction', 'Script', 'LocalScript', 'ModuleScript', 'ScreenGui', 'Frame', 'TextLabel', 'TextButton'].includes(args.className), 'Class is not supported in v0.1');
    change.className = args.className;
    change.source = text(args.source ?? '', 100000);
  }
  return change;
}
export async function callTool(app, run, name, args = {}) {
  if (typeof args === 'string') { try { args = JSON.parse(args || '{}'); } catch { args = {}; } }
  if (!args || typeof args !== 'object') args = {};
  check(TOOLS.some(t => t.name === name), 'Unknown tool');
  const project = run.project;
  if (name === 'hosted_plugin_example') return hostedExample();
  if (name === 'list_hosted_plugins') return app.command(project, run.session, 'hosted_plugin', { operation: 'list' });
  if (name === 'read_hosted_plugin') return app.command(project, run.session, 'hosted_plugin', { operation: 'export', id: safeId(args.id) });
  if (name === 'manage_hosted_plugin') {
    check(['install', 'open', 'stop', 'toggle', 'rollback', 'remove', 'refresh'].includes(args.operation), 'Invalid hosted plugin operation');
    const payload = { operation: args.operation };
    if (args.operation === 'install') {
      payload.package = JSON.parse(text(args.package, 400000));
      if (args.expectedVersion !== undefined) { check(Number.isInteger(args.expectedVersion) && args.expectedVersion >= 0, 'Invalid expectedVersion'); payload.expectedVersion = args.expectedVersion; }
    } else if (args.operation !== 'refresh') payload.id = safeId(args.id);
    if (args.operation === 'toggle') { check(typeof args.enabled === 'boolean', 'enabled must be boolean'); payload.enabled = args.enabled; }
    return app.command(project, run.session, 'hosted_plugin', payload);
  }

  if (name === 'custom_plugin_reference') return pluginReference();
  if (name === 'check_custom_plugin') return app.plugins.validate(project, run.session, args.id);
  if (name === 'list_custom_plugins') return app.plugins.list(project);
  if (name === 'save_custom_plugin') return app.plugins.save(project, args);
  if (name === 'run_custom_plugin') return app.plugins.run(project, run.session, args.id);
  if (name === 'get_context') {
    switch (args.section) {
      case 'document': return app.store.document(project);
      case 'checkpoint': return app.store.state(project).checkpoint;
      case 'work': return agentMemory(app.store, project, args.query);
      case 'flow': return { boards: listBoards(app.store, project) };
      case 'skills': return app.skills.list(project).filter(s => s.enabled);
      case 'changes': return app.store.history(project, 20);
      default: throw new Error('Unknown context section');
    }
  }
  if (name === 'list_docs') return app.store.listDocs(project);
  if (name === 'read_doc') return app.store.readDoc(project, args.name);
  if (name === 'update_tasks') {
    const tasks = cleanTasks(args.tasks);
    const done = tasks.filter(t => t.status === 'done').length;
    return { updated: true, done, total: tasks.length, message: 'Task list shown to the user. Keep working; update it as tasks start and finish.' };
  }
  if (name === 'read_attachment') return app.attachments.read(project, safeId(String(args.id || '')), args.startLine, args.lineCount);
  if (name === 'search_roblox_docs') { check(app.docs, 'Roblox docs are not available'); return app.docs.search(text(String(args.query ?? ''), 300), args.source || 'all'); }
  if (name === 'read_roblox_doc') { check(app.docs, 'Roblox docs are not available'); return app.docs.read(text(String(args.target ?? ''), 500)); }
  if (name === 'read_skill') return app.skills.read(project, safeId(args.id));
  if (name === 'read_skill_file') return app.skills.readResource(project, safeId(args.id), args.path);
  if (name === 'save_skill') {
    const skill = app.skills.save(project, { id: args.id ? safeId(args.id) : undefined, name: args.name, description: args.description, instructions: args.instructions, author: 'ai' });
    app.wake(true);
    return { saved: true, id: skill.id, name: skill.name, enabled: skill.enabled,
      message: 'Saved in the Skills tab. Report it in one short line (name and id); do not repeat the instructions.' };
  }
  if (name === 'save_checkpoint') {
    app.store.update(project, s => { s.checkpoint = text(args.content, 6000); }); app.wake(true); return { saved: true };
  }
  if (name === 'remember_work') return rememberWork(app.store, project, args);
  if (name === 'draw_flow') {
    const board = drawOnBoard(app.store, project, args);
    app.store.journal(project, { kind: 'flow', summary: `AI drew flow "${board.name}" (${board.flow.nodes.length} nodes)` });
    app.wake(true);
    return { board: board.name, nodes: board.flow.nodes.length, links: board.flow.edges.length,
      message: 'Drawn on the Flow tab. Report it in one short line; do not repeat the diagram as text.' };
  }
  if (name === 'read_flow') return args.board ? compactBoard(getBoard(app.store, project, args.board)) : { boards: listBoards(app.store, project) };
  if (name === 'propose_change') {
    const validated = validateChange(args);
    const change = { ...validated, project, session: run.session, run: run.id };
    check([...app.proposals.values()].filter(p => p.project === project && p.status === 'pending').length < 100, 'Too many pending changes');
    app.proposals.set(change.id, change); app.saveProposals?.(project);
    app.store.journal(project, { kind: 'proposal', proposalId: change.id, summary: change.reason, status: 'pending' });
    app.wake(true);
    return { id: change.id, status: 'pending', message: 'User must apply this change in the Changes tab. Continue other analysis; do not poll repeatedly or claim it is applied.' };
  }
  if (name === 'change_status') {
    const proposal = app.proposals.get(safeId(args.id));
    check(proposal?.project === project, 'Proposal not found');
    return { id: proposal.id, status: proposal.status, result: proposal.result };
  }
  if (name === 'run_luau') return app.command(project, run.session, 'execute_luau', { code: withBuildKit(text(args.code, 600000)) });
  if (name === 'anim_nesia') {
    check(['open','status','action'].includes(args.operation), 'Unknown native Nesia operation');
    let data = args.data;
    if (typeof data === 'string') data = JSON.parse(data);
    if (args.operation === 'action') check(typeof args.action === 'string' && args.action.length > 0, 'Native action required');
    return app.command(project, run.session, 'anim_nesia', { operation: args.operation, action: args.action, data });
  }
  if (name === 'anim_rig' || name === 'anim_build') {
    const path = Array.isArray(args.path) ? args.path.slice(0, 30).map(p => text(String(p), 200)) : undefined;
    if (name === 'anim_rig') return app.command(project, run.session, 'anim_rig', { path });
    let animation = args.animation;
    if (typeof animation === 'string') { try { animation = JSON.parse(animation); } catch { animation = looseJSON(animation); } }
    check(animation && Array.isArray(animation.keyframes) && animation.keyframes.length > 0 && animation.keyframes.length <= 400, 'animation.keyframes: 1-400 keyframes');
    const result = await app.command(project, run.session, 'anim_build', { path, animation });
    return { ...result, message: 'Saved and opened in the Animate tab. Check it: watch it from the side and front (screenshot during a pose if you can), then fix timing or poses with another anim_build using the same name.' };
  }
  if (name === 'ui_examples') {
    if (!args.id) return { examples: listExamples(), message: 'Call ui_examples with an id to get one. Design notes: read_skill_file("roblox-ui-studio", "references/example-<id>.md").' };
    return readExample(args.id);
  }
  if (name === 'ui_check') {
    const { doc, warnings } = parseDoc(args.rbxui);
    const checked = checkDoc(doc);
    return { errors: checked.errors, warnings: [...warnings, ...checked.warnings], imageRefs: imageRefs(doc),
      message: checked.errors.length ? 'Fix the errors before ui_install.' : 'No errors. Fix the warnings that matter, then ui_install.' };
  }
  if (name === 'ui_list') return (await app.command(project, run.session, 'execute_luau', { code: LIST_CODE, noUndo: true }))?.returned || '';
  if (name === 'ui_pull') {
    const names = Array.isArray(args.names) ? args.names.slice(0, 20).map(n => text(String(n), 80)) : [];
    const result = await app.command(project, run.session, 'execute_luau', { code: pullCode(names), noUndo: true });
    return result?.returned || '';
  }
  if (name === 'ui_install') {
    const { doc, warnings } = parseDoc(args.rbxui);
    const checked = checkDoc(doc);
    if (checked.errors.length) return { installed: false, errors: checked.errors, warnings: checked.warnings, message: 'Not installed: fix these errors and call ui_install again.' };
    // Attached images are uploaded once per project (EditableImage + AssetService:CreateAssetAsync in the plugin).
    const map = assetMap(app.store, project); const uploaded = []; const failed = [];
    for (const ref of imageRefs(doc)) {
      if (map[ref]) continue;
      const id = attachmentIdOf(ref);
      if (!id) continue;
      try {
        // An attached file, or an image a tool returned (screenshot, Figma frame) saved with the screenshots.
        let meta;
        try { meta = app.attachments.meta(project, id); } catch { app.screens.file(project, id); meta = { id, kind: 'image', name: 'UI image' }; }
        check(meta.kind === 'image', `${meta.name} is not an image`);
        const result = await app.command(project, run.session, 'upload_image', { id: meta.id, name: meta.name.replace(/\.[^.]+$/, '').slice(0, 50) || 'UI image' });
        check(result?.assetId, 'Upload returned no asset id');
        map[ref] = `rbxassetid://${result.assetId}`; uploaded.push(`${meta.name} → ${map[ref]}`);
      } catch (error) { failed.push(`${ref}: ${error.message}`); }
    }
    if (uploaded.length) saveAssetMap(app.store, project, map);
    const missing = resolveImages(doc, map);
    const result = await app.command(project, run.session, 'execute_luau', { code: installCode(doc) });
    app.store.journal(project, { kind: 'ui', summary: `Installed GUI ${doc.screens.map(s => s.Name).join(', ')}` });
    return { installed: true, result: result?.returned || '', screens: doc.screens.map(s => s.Name), warnings: [...warnings, ...checked.warnings].slice(0, 60),
      ...(uploaded.length ? { uploaded } : {}), ...(failed.length ? { uploadFailed: failed } : {}),
      ...(missing.length ? { imagesLeftEmpty: missing.slice(0, 20), imageNote: 'These images are not on Roblox: use rbxassetid://… or attachment:<id> of an image the user attached.' } : {}),
      message: 'Installed in StarterGui (Ctrl+Z undoes it). StarterGui shows in the edit viewport: take a screenshot, compare with the request/reference and the checklist, fix and install again.' };
  }
  if (name === 'inspect_build') {
    const result = await app.command(project, run.session, 'execute_luau', { code: inspectCode(normalizePath(args.path)), noUndo: true });
    return result?.returned || result;
  }
  if (name === 'project_tree') {
    const path = normalizePath(args.path);
    args = { path: path.length ? validatePath(path) : [], depth: Math.max(1, Math.min(4, Number(args.depth) || 2)) };
  }
  if (name === 'search_scripts') {
    const query = [args.query, args.pattern, args.text, args.keyword, args.name, args.search].find(v => typeof v === 'string' && v.trim());
    check(query, 'search_scripts needs {"query": "text to find"}');
    args = { query: text(query.trim(), 300) };
  }
  if (name === 'read_script') args = { path: validatePath(args.path), startLine: Math.max(1, Number(args.startLine) || 1), lineCount: Math.max(1, Math.min(200, Number(args.lineCount) || 200)) };
  return app.command(project, run.session, name, args);
}

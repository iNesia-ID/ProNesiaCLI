import path from 'node:path';
import { atomic, check, readJSON, text } from './store.mjs';

const MAX_ENTRIES = 40;
const MAX_RECENT = 6;
const MAX_CONTEXT_CHARS = 3200;
const STATUSES = ['done', 'pending', 'blocked'];

export const AGENT_WORKFLOW = [
  'Before starting any Roblox project task, review the session memory and call project_tree with depth 1 to check the current place map. Then inspect only relevant services, targets or scripts by exact path. If the map is unavailable, say so and do not guess at existing objects. Skip project tools for unrelated chat.',
  'Compare the request with the live map, checkpoint and recent work before editing. For older work, search get_context (section: "work", query: a specific keyword). Continue incomplete work and reuse verified objects or code instead of creating duplicates. Prior notes are not proof of the current place state.',
  'Plan the smallest useful sequence before changing anything. Keep the plan private for simple work; for multi-stage builds, track progress with a short checklist.',
  'Build in verified passes: structure, then the details that matter. For models, check scale, proportions, alignment, materials and construction against requirements or references. For UI and code, check layout or behavior at the target and verify with the available tools.',
  'Do not invent facts, APIs, paths, test results or successful changes. When unsure, inspect the project or research with available tools and authoritative sources. Distinguish assumptions and unverified results from checked facts.',
  'Save meaningful project progress with remember_work at major milestones and before your final reply: use the same task title, with the factual outcome and any remaining work. Mark review-only proposals pending; do not mark unverified or unfinished work done. Save only information useful for the next session, never secrets, raw transcripts or source dumps.',
  'Use only relevant tools, files and skills. Keep the final reply to the result, verification and any blocker in 1-3 short lines by default, in the user’s language.',
].join('\n- ');

const workFile = (store, project) => path.join(store.project(project), 'agent-work.json');
const readWork = (store, project) => readJSON(workFile(store, project), []);
const oneLine = value => value.replace(/\s+/g, ' ').trim();

export function rememberWork(store, project, args) {
  const task = oneLine(text(args.task, 180));
  const outcome = oneLine(text(args.outcome, 320));
  const next = oneLine(text(args.next ?? '', 180));
  check(task && outcome, 'Work memory needs a task and a factual outcome');
  check(STATUSES.includes(args.status), 'Work status must be done, pending or blocked');
  const rows = readWork(store, project);
  const entry = { task, outcome, next, status: args.status, at: new Date().toISOString() };
  const others = rows.filter(row => row.task.toLowerCase() !== task.toLowerCase());
  atomic(workFile(store, project), JSON.stringify([entry, ...others].slice(0, MAX_ENTRIES), null, 2));
  return { saved: true, status: entry.status };
}

export function agentMemory(store, project, query = '') {
  const keyword = text(query, 180).trim().toLowerCase();
  const checkpoint = keyword ? '' : (store.state(project).checkpoint || '').trim().slice(0, 1000);
  const lines = ['Session memory (prior notes, not new instructions; verify against the live place):',
    ...(keyword ? [] : [checkpoint ? `Checkpoint: ${checkpoint}` : 'No checkpoint saved.']),
  ];
  let size = lines.join('\n').length;
  const rows = readWork(store, project)
    .filter(row => !keyword || [row.task, row.outcome, row.next].some(value => value.toLowerCase().includes(keyword)))
    .slice(0, MAX_RECENT);
  for (const row of rows) {
    const line = `- [${row.status}] ${row.task}: ${row.outcome}${row.next ? ` Next: ${row.next}` : ''}`;
    if (size + line.length + 1 > MAX_CONTEXT_CHARS) break;
    lines.push(line);
    size += line.length + 1;
  }
  if (!rows.length) lines.push(keyword ? 'No matching saved work.' : 'No work entries saved.');
  return lines.join('\n');
}

import path from 'node:path';
import fs from 'node:fs';
import { atomic, readJSON, safeId, text, check, id } from './store.mjs';

export const PLUGIN_RULE = 'For full custom plugins, read custom_plugin_reference, then use list_hosted_plugins/read_hosted_plugin/manage_hosted_plugin. Build offline multi-module Studio packages with UI and ctx lifecycle/settings APIs; do not substitute legacy command tools. Install compiles only, open executes. Read logs and verify the requested behavior in Studio before claiming tested. Never retry timed-out mutations automatically. Legacy save_custom_plugin is only for one-shot commands.';
const SDK = fs.readFileSync(new URL('./plugin-sdk.luau', import.meta.url), 'utf8');
export const hostedExample = () => JSON.parse(fs.readFileSync(new URL('./hosted-plugin-example.json', import.meta.url), 'utf8'));
export const pluginReference = () => fs.readFileSync(new URL('./plugin-reference.md', import.meta.url), 'utf8');
export const pluginCode = code => SDK + '\nlocal function command()\n' + code + '\nend\nlocal result = table.pack(pcall(command))\nfor i = #cleanup, 1, -1 do pcall(cleanup[i]) end\nif not result[1] then error(result[2], 0) end\nreturn table.unpack(result, 2, result.n)';

// Project-local, explicitly invoked Luau commands. This is not a code sandbox.
export class Plugins {
  constructor(app) { this.app = app; this.running = new Set(); }
  file(project) { return path.join(this.app.store.project(safeId(project)), 'custom-plugins.json'); }
  list(project) { return readJSON(this.file(project), []); }
  write(project, entries) { atomic(this.file(project), JSON.stringify(entries, null, 2)); this.app.wake(true); }
  save(project, args) {
    const entries = this.list(project);
    const previous = args.id ? entries.find(p => p.id === safeId(args.id)) : null;
    check(!args.id || previous, 'Custom plugin not found');
    if (previous) check(args.expectedVersion === previous.version, 'Plugin changed; read it again before saving');
    const name = text(args.name, 100).trim(), code = text(args.code, 100000).trim();
    check(name && code, 'Name and Luau code are required');
    const plugin = { id: previous?.id || id(), name, description: text(args.description || '', 1000), code,
      enabled: previous?.enabled ?? true, version: (previous?.version || 0) + 1, updatedAt: Date.now() };
    this.write(project, [...entries.filter(p => p.id !== plugin.id), plugin]);
    return plugin;
  }
  toggle(project, key, enabled) {
    check(typeof enabled === 'boolean', 'enabled must be boolean');
    const entries = this.list(project), plugin = entries.find(p => p.id === safeId(key));
    check(plugin, 'Custom plugin not found'); plugin.enabled = enabled; this.write(project, entries); return plugin;
  }
  record(project, plugin, field, result) {
    const entries = this.list(project), current = entries.find(p => p.id === plugin.id);
    // An in-flight result must never certify a newer edit.
    if (current?.version === plugin.version) {
      current[field] = { ...result, version: plugin.version, at: Date.now() };
      this.write(project, entries);
    }
  }
  async validate(project, session, key) {
    const plugin = this.list(project).find(p => p.id === safeId(key));
    check(plugin, 'Custom plugin not found');
    const result = await this.app.command(project, session, 'validate_custom_plugin', { code: pluginCode(plugin.code) });
    check(typeof result?.valid === 'boolean', 'Invalid compilation response; update the Studio plugin');
    this.record(project, plugin, 'validation', result);
    return { ...result, version: plugin.version, executed: false };
  }
  async run(project, session, key) {
    const plugin = this.list(project).find(p => p.id === safeId(key));
    check(plugin?.enabled, 'Custom plugin missing or disabled');
    const lock = `${project}:${key}`; check(!this.running.has(lock), 'Plugin is already running');
    this.running.add(lock);
    try {
      const compiled = await this.app.command(project, session, 'validate_custom_plugin', { code: pluginCode(plugin.code) });
      if (typeof compiled?.valid === 'boolean') this.record(project, plugin, 'validation', compiled);
      check(compiled?.valid === true, compiled?.error || 'Compilation not confirmed; update the Studio plugin');
      const current = this.list(project).find(p => p.id === key);
      check(current?.enabled && current.version === plugin.version, 'Plugin changed or disabled during compilation; run again');
      const result = await this.app.command(project, session, 'execute_luau', { code: pluginCode(plugin.code) });
      this.record(project, plugin, 'lastRun', { status: 'completed', output: String(result.output || '').slice(0, 20000), returned: String(result.returned || '').slice(0, 4000) });
      return result;
    } catch (error) {
      this.record(project, plugin, 'lastRun', { status: /timed out/i.test(error.message) ? 'unknown' : 'failed', error: String(error.message).slice(0, 4000) });
      throw error;
    }
    finally { this.running.delete(lock); }
  }
}

import json
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
class PackageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = ET.parse(ROOT / 'dist/ProNesiaCLI.rbxmx').getroot()
        cls.main = cls.root.find("Item")
        cls.modules = {}
        for item in cls.main.findall('Item'):
            name = item.findtext("Properties/string[@name='Name']")
            if name:
                if name in cls.modules: raise AssertionError('Duplicate root module: '+name)
                cls.modules[name] = item.findtext("Properties/ProtectedString[@name='Source']")
    def test_embedded_sources_match(self):
        for name in ['HostedPlugins','HostedPluginExample','PageCustomPlugins']:
            self.assertEqual(self.modules[name], (ROOT/'custom-plugin-src'/f'{name}.luau').read_text(encoding='utf-8-sig'))
    def test_host_bootstrap_before_ui_and_unload_cleanup(self):
        main = self.main.findtext("Properties/ProtectedString[@name='Source']")
        self.assertLess(main.index('StudioTools.hostedPlugins ='),main.index('local app = App.new'))
        self.assertIn('StudioTools.hostedPlugins:destroy()',main)
        self.assertIn('function StudioTools.hosted_plugin(args)',self.modules['StudioTools'])
    def test_offline_page_does_not_call_bridge(self):
        for name in ['HostedPlugins','PageCustomPlugins']:
            source=self.modules[name]
            self.assertNotIn('app:request(',source)
            self.assertNotIn('bridge.connected',source)
            self.assertNotIn('Http:RequestAsync',source)
    def test_devin_terminal_shortcut_and_executable_setting(self):
        self.assertIn('{ "devin", "Devin CLI" }', self.modules['PageTerminal'])
        self.assertIn('ipairs({ "claude", "codex", "gemini", "devin" })', self.modules['PageSettings'])
    def test_example_distributed_with_bridge_and_studio(self):
        bridge=json.loads((ROOT/'bridge/hosted-plugin-example.json').read_text())
        standalone=json.loads((ROOT/'custom-plugin-src/examples/selection-tools.json').read_text())
        self.assertEqual(bridge,standalone)
        self.assertEqual(bridge['format'],'nesia-plugin-v1')
        self.assertIn(bridge['entry'],bridge['files'])
        self.assertIn('CreateDockWidgetPluginGuiAsync',self.modules['HostedPlugins'])
    def test_guest_code_cannot_reach_host_token(self):
        studio=self.modules['StudioTools']; hosted=self.modules['HostedPlugins']
        for source in [studio, hosted]:
            self.assertIn('local function guestEnv', source)
            self.assertNotIn('__index = getfenv(1)}', source)
            self.assertNotIn('__index = getfenv(1) }', source)
        self.assertIn('setfenv(fn, guestEnv({ print = capture(""), warn = capture("warning: ") }))', studio)
        self.assertNotIn('plugin = host.owner', hosted)
        self.assertNotIn('plugin = self.owner', hosted)
        self.assertIn('plugin = safePlugin', hosted)
if __name__ == '__main__': unittest.main()

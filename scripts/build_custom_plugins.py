from pathlib import Path
import re
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape
p=Path(__file__).resolve().parents[1]/'dist/ProNesiaCLI.rbxmx'
s=p.read_text(encoding='utf-8')
for name in ['HostedPlugins','HostedPluginExample','PageCustomPlugins']:
 source=(p.parent.parent/'custom-plugin-src'/f'{name}.luau').read_text(encoding='utf-8-sig')
 pattern=rf'(<Item class="ModuleScript" referent="ProNesiaSource_{name}"><Properties><string name="Name">{name}</string><ProtectedString name="Source">)(.*?)(</ProtectedString>)'
 s,n=re.subn(pattern,lambda m:m[1]+escape(source)+m[3],s,flags=re.S)
 if n==0:
  marker='<Item class="ModuleScript" referent="ProNesiaSource_PageConnectors">'
  assert s.count(marker)==1
  s=s.replace(marker,f'<Item class="ModuleScript" referent="ProNesiaSource_{name}"><Properties><string name="Name">{name}</string><ProtectedString name="Source">'+escape(source)+'</ProtectedString></Properties></Item>'+marker)
 else: assert n==1
if 'StudioTools.hostedPlugins = ' not in s:
 s=s.replace('local app = App.new(widget, bridge, StudioTools)', 'StudioTools.hostedPlugins = require(script.HostedPlugins).new(plugin)\nlocal app = App.new(widget, bridge, StudioTools)')
 s=s.replace('alive = false; app:destroy(); bridge:disconnect()', 'alive = false; StudioTools.hostedPlugins:destroy(); app:destroy(); bridge:disconnect()')
if 'function StudioTools.hosted_plugin(args)' not in s:
 code='''function StudioTools.hosted_plugin(args)
 local runtime = assert(StudioTools.hostedPlugins, "Update Nesia plugin to enable local packages")
 if args.operation == "list" then return runtime:list() end
 if args.operation == "refresh" then return runtime:refresh() end
 if args.operation == "install" then return runtime:install(args.package, args.expectedVersion) end
 if args.operation == "export" then return runtime:export(args.id) end
 if args.operation == "open" then return runtime:open(args.id) end
 if args.operation == "stop" then runtime:stop(args.id); return {stopped = true} end
 if args.operation == "toggle" then return runtime:toggle(args.id, args.enabled) end
 if args.operation == "rollback" then return runtime:rollback(args.id) end
 if args.operation == "remove" then return runtime:remove(args.id) end
 error("Unknown hosted plugin operation")
end

'''
 s=s.replace('function StudioTools.dispatch(name, args)',escape(code)+'function StudioTools.dispatch(name, args)')
ET.fromstring(s)
p.write_text(s,encoding='utf-8')
print('Hosted plugin runtime and offline manager embedded.')

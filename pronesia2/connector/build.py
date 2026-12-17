#!/usr/bin/env python3
"""Bangun ProNesiaConnector.rbxmx (plugin penghubung tanpa panel) untuk ProNesia CLI 2.

Modul Studio diambil dari plugin v1 (dist/ProNesiaCLI.rbxmx) supaya perilaku tool sama persis, lalu Bridge
diarahkan ke port 38475. Token tidak ditulis di sini: pronesia2 install menyisipkan modul Config di tempat
<!--PRONESIA_CONFIG--> saat memasang plugin.

Juga membangun ProNesiaAnimator.rbxmx: editor animasi Nesia dari v1 (AnimatorEngine, AnimatorNative,
AnimatorWorkspace) sebagai plugin terpisah yang boleh dipasang, supaya plugin penghubung tetap ringan.

Pakai: python3 pronesia2/connector/build.py   (dari akar repo)   |   --check: hanya cek file terbaru
"""
import os
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
SOURCE = os.path.join(REPO, "dist", "ProNesiaCLI.rbxmx")
OUT = os.path.join(HERE, "ProNesiaConnector.rbxmx")
ANIMATOR_OUT = os.path.join(HERE, "ProNesiaAnimator.rbxmx")
ANIMATOR_MODULES = ["AnimatorNative", "AnimatorWorkspace"]
FROM_V1 = ["Bridge", "StudioTools", "Attach", "Animation", "AnimationEase", "LogForwarder", "Version", "ScriptIndex", "Snapshot", "AnswerUndo", "HostedPlugins"]
PATCHES = {
    "Bridge": [
        ('self.url = "http://localhost:38471"', 'self.url = "http://localhost:38475"'),
        ("-- HTTP client for the local Windows bridge (localhost:38471).", "-- HTTP client for ProNesia CLI 2 (localhost:38475)."),
        ('Update ProNesiaCLI with \\"pronesia install\\".', 'Reinstall the connector from ProNesia CLI 2 (Settings).'),
        ('Bridge is not running. No reinstall needed: run \\"pronesia start\\" in a terminal, or open Start menu > ProNesiaCLI > Start ProNesiaCLI.',
         'ProNesia CLI 2 is not running. Open pronesia2.exe.'),
        # Jangan menulis ke Workspace saat Studio sedang membuka place: tunda, dan hanya kalau belum ada.
        ('if game:GetService("RunService"):IsEdit() then pcall(function() workspace:SetAttribute("ProNesiaProject", id) end) end',
         'if game:GetService("RunService"):IsEdit() then task.delay(15, function() if workspace:GetAttribute("ProNesiaProject") == nil then pcall(function() workspace:SetAttribute("ProNesiaProject", id) end) end end) end'),
    ],
}


def v1_root():
    return ET.parse(SOURCE).getroot()


def v1_modules(root):
    main = root.find("Item")
    found = {}
    for item in main.findall("Item"):
        props = item.find("Properties")
        name = source = None
        for p in props:
            if p.get("name") == "Name":
                name = p.text or ""
            if p.get("name") == "Source":
                source = p.text or ""
        if name in FROM_V1:
            assert item.get("class") == "ModuleScript", name
            assert not item.findall("Item"), f"{name} has children; update build.py"
            found[name] = source
    missing = [n for n in FROM_V1 if n not in found]
    assert not missing, f"Missing in v1 plugin: {missing}"
    for name, patches in PATCHES.items():
        for old, new in patches:
            assert old in found[name], f"Patch target not found in {name}: {old[:60]}"
            found[name] = found[name].replace(old, new)
    return found


def item(cls, ref, name, source, children=""):
    return (f'<Item class="{cls}" referent="{ref}"><Properties><string name="Name">{escape(name)}</string>'
            f'<ProtectedString name="Source">{escape(source)}</ProtectedString></Properties>{children}</Item>')


def build(root):
    modules = v1_modules(root)
    with open(os.path.join(HERE, "src", "Extras.luau"), encoding="utf-8") as f:
        modules["Extras"] = f.read()
    with open(os.path.join(HERE, "src", "init.server.luau"), encoding="utf-8") as f:
        main = f.read()
    children = "".join(item("ModuleScript", f"PNC2_{n}", n, modules[n]) for n in sorted(modules))
    body = item("Script", "PNC2_Main", "ProNesiaConnector", main, children + "<!--PRONESIA_CONFIG-->")
    return "<roblox version=\"4\">" + body + "</roblox>\n"


def build_animator(root):
    """Plugin editor animasi: mesin Nesia v1 apa adanya, ditambah peluncur dan jembatan ke plugin penghubung."""
    main = root.find("Item")
    parts = {}
    for child in main.findall("Item"):
        name = next((p.text for p in child.find("Properties") if p.get("name") == "Name"), "")
        if name == "AnimatorEngine" or name in ANIMATOR_MODULES:
            parts[name] = child
    missing = [n for n in ["AnimatorEngine"] + ANIMATOR_MODULES if n not in parts]
    assert not missing, f"Missing in v1 plugin: {missing}"
    engine = parts["AnimatorEngine"]
    assert engine.get("class") == "Folder" and engine.find("Item[@class='ModuleScript']") is not None, "AnimatorEngine looks wrong"
    referents = {item.get("referent") for item in engine.iter("Item")}
    for ref in engine.iter("Ref"):
        assert ref.text in (None, "", "null") or ref.text in referents, "AnimatorEngine points outside itself; update build.py"
    for name in ANIMATOR_MODULES:
        assert parts[name].get("class") == "ModuleScript" and not parts[name].findall("Item"), f"{name} changed shape; update build.py"
    with open(os.path.join(HERE, "src", "animator.server.luau"), encoding="utf-8") as f:
        launcher = f.read()
    children = "".join(ET.tostring(parts[n], encoding="unicode") for n in ["AnimatorEngine"] + ANIMATOR_MODULES)
    shared = root.find("SharedStrings")
    used = {p.text for p in engine.iter("SharedString")}
    if used:
        assert shared is not None, "SharedStrings missing in v1 plugin"
        known = {s.get("md5") for s in shared}
        assert used <= known, "SharedString missing in v1 plugin"
    body = item("Script", "PNA2_Main", "ProNesiaAnimator", launcher, children)
    tail = ET.tostring(shared, encoding="unicode") if used else ""
    return "<roblox version=\"4\">" + body + tail + "</roblox>\n"


def write_or_check(path, text):
    name = os.path.basename(path)
    if "--check" in sys.argv:
        current = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
        if current != text:
            sys.exit(f"{name} is out of date: run python3 pronesia2/connector/build.py")
        print(f"{name} is up to date")
    else:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        print(f"Wrote {path} ({len(text)} bytes)")


if __name__ == "__main__":
    source = v1_root()
    text = build(source)
    ET.fromstring(text.replace("<!--PRONESIA_CONFIG-->", ""))  # XML valid
    animator = build_animator(source)
    ET.fromstring(animator)  # XML valid
    write_or_check(OUT, text)
    write_or_check(ANIMATOR_OUT, animator)

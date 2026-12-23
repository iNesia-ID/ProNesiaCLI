#!/usr/bin/env python3
"""Jalankan tests/luau/project_map.luau dengan isi src/assets/project-map.luau disisipkan sebagai SOURCE."""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
source = open(os.path.join(HERE, "..", "..", "src", "assets", "project-map.luau"), encoding="utf-8").read()
harness = open(os.path.join(HERE, "project_map.luau"), encoding="utf-8").read()
level = 0
while "]" + "=" * level + "]" in source:
    level += 1
eq = "=" * level
literal = "[" + eq + "[\n" + source + "\n]" + eq + "]"
with tempfile.NamedTemporaryFile("w", suffix=".luau", delete=False, encoding="utf-8") as f:
    f.write("local SOURCE = " + literal + "\n" + harness.replace("local source = SOURCE", "local source = SOURCE", 1))
    path = f.name
try:
    sys.exit(subprocess.run([os.environ.get("LUAU", "luau"), path]).returncode)
finally:
    os.unlink(path)

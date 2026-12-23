#!/usr/bin/env python3
"""Jalankan tes Luau yang memakai kode di src/assets: isi berkas aset disisipkan sebagai SOURCE.
Pakai dari akar repo:  python3 pronesia2/tests/luau/run.py project_map audit   (Luau CLI `luau` di PATH atau LUAU)"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ASSETS = {"project_map": "project-map.luau", "audit": "audit.luau"}
failed = 0
for name in sys.argv[1:] or list(ASSETS):
    source = open(os.path.join(HERE, "..", "..", "src", "assets", ASSETS[name]), encoding="utf-8").read()
    harness = open(os.path.join(HERE, name + ".luau"), encoding="utf-8").read()
    level = 0
    while "]" + "=" * level + "]" in source:
        level += 1
    eq = "=" * level
    # Berkas sementara di folder ini supaya require("./mock") tetap jalan.
    path = os.path.join(HERE, "_run_" + name + ".luau")
    with open(path, "w", encoding="utf-8") as f:
        f.write("local SOURCE = [" + eq + "[\n" + source + "\n]" + eq + "]\n" + harness)
    try:
        failed += subprocess.run([os.environ.get("LUAU", "luau"), path]).returncode != 0
    finally:
        os.unlink(path)
sys.exit(1 if failed else 0)

#!/usr/bin/env python3
"""Buat src/assets/roblox-deprecated.json dari referensi API resmi Roblox (repo Roblox/creator-docs, sumber
create.roblox.com/docs). Yang dicatat: class, member (property, method, event, callback), global dan enum yang
bertanda Deprecated atau punya deprecation_message, beserta pesan pengganti dari dokumentasi itu sendiri.

Pakai (perlu PyYAML):
  git clone --depth 1 --filter=blob:none --sparse https://github.com/Roblox/creator-docs
  git -C creator-docs sparse-checkout set content/en-us/reference/engine
  python3 pronesia2/tools/gen_deprecated.py creator-docs
"""
import json
import os
import re
import subprocess
import sys

import yaml

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "src", "assets", "roblox-deprecated.json")
MEMBER_KINDS = ["properties", "methods", "events", "callbacks", "functions"]
KIND_NAME = {"properties": "property", "methods": "method", "events": "event", "callbacks": "callback", "functions": "function"}


def clean(text):
    """Pesan dokumentasi tanpa tautan markup: `Class.BasePart.Anchored|Anchored` -> `Anchored`."""
    text = " ".join((text or "").split())
    text = re.sub(r"`(?:Class|Datatype|Enum|Library|Global)\.([^`|]+)\|([^`]+)`", r"`\2`", text)
    text = re.sub(r"`(?:Class|Datatype|Library|Global)\.([^`]+)`", r"`\1`", text)
    text = re.sub(r"`Enum\.([^`]+)`", r"`Enum.\1`", text)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    return text[:400]


def deprecated(entry):
    tags = entry.get("tags") or []
    return "Deprecated" in tags or bool((entry.get("deprecation_message") or "").strip())


def short(name):
    return re.split(r"[.:]", name)[-1]


def main(root):
    engine = os.path.join(root, "content", "en-us", "reference", "engine")
    out = {"classes": {}, "members": {}, "globals": {}, "enums": {}, "liveNames": []}
    live = set()
    for kind in ["classes", "datatypes"]:
        folder = os.path.join(engine, kind)
        for file in sorted(os.listdir(folder)):
            if not file.endswith(".yaml"):
                continue
            with open(os.path.join(folder, file), encoding="utf-8") as f:
                doc = yaml.safe_load(f) or {}
            cls = doc.get("name") or file[:-5]
            class_dead = deprecated(doc)
            if kind == "classes" and class_dead:
                out["classes"][cls] = clean(doc.get("deprecation_message"))
            for group in MEMBER_KINDS:
                for member in doc.get(group) or []:
                    name = member.get("name", "")
                    if not name:
                        continue
                    if deprecated(member):
                        out["members"][name] = {"kind": KIND_NAME[group], "message": clean(member.get("deprecation_message"))}
                    elif not class_dead:
                        live.add(short(name))
    for file in ["RobloxGlobals.yaml", "LuaGlobals.yaml"]:
        with open(os.path.join(engine, "globals", file), encoding="utf-8") as f:
            doc = yaml.safe_load(f) or {}
        for group in ["functions", "properties"]:
            for entry in doc.get(group) or []:
                if deprecated(entry):
                    out["globals"][entry["name"]] = clean(entry.get("deprecation_message"))
    folder = os.path.join(engine, "enums")
    for file in sorted(os.listdir(folder)):
        if not file.endswith(".yaml"):
            continue
        with open(os.path.join(folder, file), encoding="utf-8") as f:
            doc = yaml.safe_load(f) or {}
        enum = doc.get("name") or file[:-5]
        if deprecated(doc):
            out["enums"]["Enum." + enum] = clean(doc.get("deprecation_message"))
        for item in doc.get("items") or []:
            if deprecated(item):
                out["enums"]["Enum." + enum + "." + item["name"]] = clean(item.get("deprecation_message"))
    # Nama member yang masih hidup di class lain: cek otomatis tidak memberi peringatan untuk nama itu.
    dead_short = {short(n) for n in out["members"]}
    out["liveNames"] = sorted(dead_short & live)
    with open(os.path.join(engine, "STUDIO_VERSION"), encoding="utf-8") as f:
        studio = f.read().split()[0]
    try:
        commit = subprocess.run(["git", "-C", root, "rev-parse", "--short", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
    except Exception:
        commit = ""
    out = {"source": "Roblox/creator-docs " + commit, "studioVersion": studio, **out}
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, ensure_ascii=False, indent=0, sort_keys=True)
        f.write("\n")
    print(f"Wrote {OUT}: {len(out['classes'])} classes, {len(out['members'])} members, {len(out['globals'])} globals, {len(out['enums'])} enums")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "creator-docs")

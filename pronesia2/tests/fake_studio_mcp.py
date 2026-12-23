# Server MCP Studio tiruan untuk tes: meniru tool bawaan Roblox Studio yang dipakai ProNesia CLI 2.
import json, re, sys

playing = False
log = []
TOOLS = [
    {"name": "list_roblox_studios", "inputSchema": {"type": "object", "properties": {}}},
    {"name": "start_stop_play", "description": "Start or stop play", "inputSchema": {"type": "object", "properties": {"is_start": {"type": "boolean"}, "studio_id": {"type": "string"}}, "required": ["is_start", "studio_id"]}},
    {"name": "get_console_output", "inputSchema": {"type": "object", "properties": {"studio_id": {"type": "string"}}}},
    {"name": "screen_capture", "inputSchema": {"type": "object", "properties": {"studio_id": {"type": "string"}}}},
    {"name": "script_read", "description": "Read a script", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "studio_id": {"type": "string"}}, "required": ["path", "studio_id"]}},
    {"name": "execute_luau", "description": "Run Luau", "inputSchema": {"$schema": "x", "type": "object", "properties": {"code": {"type": "string"}, "datamodel_type": {"type": "string", "enum": ["Edit", "Client", "Server"]}, "studio_id": {"type": "string"}}, "required": ["code", "studio_id"]}},
    {"name": "user_keyboard_input", "description": "Keyboard", "inputSchema": {"type": "object", "properties": {"actions": {"type": "array"}, "studio_id": {"type": "string"}}, "required": ["studio_id"]}},
]

def text(t, error=False):
    out = {"content": [{"type": "text", "text": t}]}
    if error:
        out["isError"] = True
    return out

def call(name, args):
    global playing
    if name == "list_roblox_studios":
        return text(json.dumps({"studios": [{"id": "other", "name": "Lain"}, {"id": "s-42", "name": "Kampung Nelayan 42"}]}))
    if args.get("studio_id") != "s-42":
        return text("Unknown studio_id", True)
    if name == "start_stop_play":
        playing = bool(args["is_start"])
        log.append("Play started" if playing else "Play stopped")
        if playing:
            log.append("Server: hello from playtest")
            log.append("Server: ServerScriptService.Main:3: attempt to index nil with 'Coins'")
        return text("Playtest started" if playing else "Playtest stopped")
    if name == "get_console_output":
        return text("\n".join(log))
    if name == "screen_capture":
        return {"content": [{"type": "text", "text": "viewport"}, {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4z8AARAAI/gH/xp559wAAAABJRU5ErkJggg=="}]}
    if name == "execute_luau":
        code = args.get("code", "")
        found = re.search(r'"PNX_SCENARIO (\w+) "', code)
        if found:
            side = args.get("datamodel_type")
            if side not in ("Server", "Client"):
                return text("scenario code must run on Server or Client, got %r" % side, True)
            if not playing:
                return text("Client and Server data models exist only during a playtest", True)
            log.append("datamodel " + side)
            if "BOOM" in code:
                result = {"ok": False, "truthy": False, "value": "Script:2: BOOM"}
            elif "FAIL_ME" in code:
                result = {"ok": True, "truthy": False, "value": "false"}
            elif "humanoid:MoveTo" in code:
                result = {"ok": True, "truthy": True, "value": "2.5"}
            else:
                result = {"ok": True, "truthy": True, "value": "true"}
            line = "PNX_SCENARIO %s %s" % (found.group(1), json.dumps(result))
            log.append(line)
            # Client: hasil hanya di Output (meniru execute_luau yang tidak menampilkan nilai kembali).
            return text("ok" if side == "Client" else json.dumps(line))
        return text("ran: " + code)
    if name == "user_keyboard_input":
        log.append("keys " + json.dumps(args.get("actions")))
        return text("sent %d key actions" % len(args.get("actions") or []))
    if name == "script_read":
        return text("print('hi')")
    return text("unknown tool", True)

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method = msg.get("method")
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-studio"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        p = msg.get("params", {})
        result = call(p.get("name"), p.get("arguments") or {})
    else:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "nope"}}) + "\n")
        sys.stdout.flush()
        continue
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}) + "\n")
    sys.stdout.flush()

"""A stand-in for the Anthropic Messages API on localhost, for
tools/fence-check.sh: it answers Claude Code's main loop with a scripted
list of tool calls, one per request, then "done"; any other request (a
title, a summary) gets a short text. Every tool result Claude Code sends
back is logged as a JSON line, and whether the system prompt carries Shed's
note. Nothing leaves the computer.

    python3 -I fake_api.py PORT SCRIPT.json LOG
"""
import itertools
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port = int(sys.argv[1])
script = json.load(open(sys.argv[2]))
log = open(sys.argv[3], "a", buffering=1)
ids = itertools.count(1)


def message(content, stop):
    return {"id": f"msg_fake_{next(ids)}", "type": "message", "role": "assistant", "model": "claude-fake", "content": content,
            "stop_reason": stop, "stop_sequence": None, "usage": {"input_tokens": 10, "output_tokens": 5}}


def stream(content, stop):
    events = [{"type": "message_start", "message": message([], None)}]
    for i, block in enumerate(content):
        if block["type"] == "tool_use":
            events.append({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": block["id"], "name": block["name"], "input": {}}})
            events.append({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": json.dumps(block["input"])}})
        else:
            events.append({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}})
            events.append({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": block["text"]}})
        events.append({"type": "content_block_stop", "index": i})
    events.append({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": None}, "usage": {"output_tokens": 5}})
    events.append({"type": "message_stop"})
    return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()


def text_of(content):
    if isinstance(content, list):
        return " ".join(x.get("text", "") for x in content if isinstance(x, dict))
    return content or ""


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_HEAD(self):
        self.send_response(200)
        self.end_headers()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        path = self.path.split("?")[0]
        if path.endswith("count_tokens"):
            return self.reply_json({"input_tokens": 10})
        if not path.endswith("/v1/messages"):
            self.send_response(404)
            self.end_headers()
            return
        msgs = body.get("messages", [])
        main = any(t.get("name") == "Bash" for t in body.get("tools") or [])
        if main:
            last = msgs[-1] if msgs else {}
            for b in last.get("content") if isinstance(last.get("content"), list) else []:
                if b.get("type") == "tool_result":
                    log.write(json.dumps({"result_for": b.get("tool_use_id"), "is_error": b.get("is_error", False), "content": text_of(b.get("content"))}) + "\n")
            if len(msgs) == 1:
                log.write(json.dumps({"note": "Shed (the app running this conversation) fences you" in json.dumps(body.get("system"))}) + "\n")
            step = sum(1 for m in msgs if m.get("role") == "user" and isinstance(m.get("content"), list)
                       for b in m["content"] if isinstance(b, dict) and b.get("type") == "tool_result")
            if step < len(script):
                call = script[step]
                content = [{"type": "tool_use", "id": f"toolu_{step:02d}", "name": call["name"], "input": call["input"]}]
                log.write(json.dumps({"call": f"toolu_{step:02d}", "name": call["name"], "input": call["input"]}) + "\n")
                stop = "tool_use"
            else:
                content, stop = [{"type": "text", "text": "done"}], "end_turn"
        else:
            content, stop = [{"type": "text", "text": "ok"}], "end_turn"
        if body.get("stream"):
            data = stream(content, stop)
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.send_header("content-length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        else:
            self.reply_json(message(content, stop))

    def reply_json(self, obj):
        data = json.dumps(obj).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()

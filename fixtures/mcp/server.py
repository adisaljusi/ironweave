#!/usr/bin/env python3
"""Offline MCP peer. HTTP binds an ephemeral loopback port and prints its URL."""
import argparse
import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from queue import Queue

VERSION = "2025-06-18"
FORM = {"type": "object", "properties": {"zone": {"type": "string", "enum": ["west", "east"]}}, "required": ["zone"]}
INPUT = {"type": "object", "properties": {"order": {"type": "integer", "minimum": 1}}, "required": ["order"], "additionalProperties": False}
parser = argparse.ArgumentParser()
parser.add_argument("--http", action="store_true")
parser.add_argument("--mode", default="normal")
parser.add_argument("--log")
args = parser.parse_args()


def record(event):
    if args.log:
        with open(args.log, "a", encoding="utf-8") as log:
            log.write(json.dumps(event) + "\n")


def response(request, result):
    return {"jsonrpc": "2.0", "id": request["id"], "result": result}


def dispatch(request):
    method = request.get("method")
    record(request)
    if method == "initialize":
        assert request["params"]["protocolVersion"] == VERSION
        negotiated = response(request, {
            "protocolVersion": "1900-01-01" if args.mode == "version" else VERSION,
            "serverInfo": {"name": "warehouse", "version": "7"},
            "capabilities": {} if args.mode == "capabilities" else {"tools": {}},
        })
        if args.mode == "correlation":
            negotiated["id"] = "unknown"
        return negotiated
    if method == "notifications/initialized":
        return None
    if method == "tools/list":
        schema = {"type": "object", "properties": {"x": {"type": "invalid"}}} if args.mode == "schema" else INPUT
        tool = {"name": "lookup", "description": "Lookup by order", "inputSchema": schema}
        if args.mode == "output":
            tool["outputSchema"] = {"type": "object", "required": ["status"], "properties": {"status": {"type": "integer"}}}
        return response(request, {"tools": [tool]})
    if method == "tools/call":
        assert request["params"]["name"] == "lookup"
        if args.mode == "output":
            return response(request, {"content": [], "structuredContent": {"status": "wrong"}})
        return {"jsonrpc": "2.0", "id": "form-81", "method": "elicitation/create",
                "params": {"message": "Which zone?", "requestedSchema": FORM}}
    raise ValueError(method)


def finish(call, answer):
    record(answer)
    assert answer["id"] == "form-81"
    decision = answer.get("result")
    if not decision or decision["action"] != "accept":
        return response(call, {"isError": True, "content": [{"type": "text", "text": "lookup declined"}]})
    zone = decision["content"]["zone"]
    assert zone in ("east", "west")
    order = call["params"]["arguments"]["order"]
    return response(call, {"content": [{"type": "text", "text": f"{zone}/order-{order}"}]})


def stdio():
    for line in sys.stdin:
        request = json.loads(line)
        result = dispatch(request)
        if result:
            record({"sent": result})
            print(json.dumps(result), flush=True)
        if result and result.get("method") == "elicitation/create":
            answer = sys.stdin.readline()
            if answer:
                print(json.dumps(finish(request, json.loads(answer))), flush=True)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *unused):
        pass

    def reply(self, code, content_type):
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.end_headers()

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if request.get("method") != "initialize":
            assert self.headers["MCP-Protocol-Version"] == VERSION
        if "method" not in request:
            self.server.answers.put(request)
            self.reply(202, "application/json")
            return
        result = dispatch(request)
        if result:
            record({"sent": result})
        if request["method"] == "tools/call":
            self.reply(200, "text/event-stream")
            self.event(result)
            self.event(finish(request, self.server.answers.get(timeout=10)))
        elif result is None:
            self.reply(202, "application/json")
        else:
            self.reply(200, "application/json")
            self.wfile.write(json.dumps(result).encode())

    def event(self, message):
        self.wfile.write(("event: message\ndata: " + json.dumps(message) + "\n\n").encode())
        self.wfile.flush()


if args.http:
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.answers = Queue()
        print(f"http://127.0.0.1:{server.server_port}/mcp", flush=True)
        threading.Thread(target=lambda: (sys.stdin.read(), server.shutdown()), daemon=True).start()
        server.serve_forever(poll_interval=0.05)
else:
    stdio()

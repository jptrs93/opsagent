#!/usr/bin/env python3
import json
import os
import sys
import tempfile
import threading
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
ITEMS = os.path.join(HERE, "items.json")
RESPONSES = os.path.join(HERE, "responses.json")
PAGE = os.path.join(HERE, "index.html")
DECISIONS = {"approved", "declined", "agreed", ""}
LOCK = threading.Lock()


def load():
    if not os.path.exists(RESPONSES):
        return {"responses": {}}
    with open(RESPONSES) as f:
        return json.load(f)


def save(data):
    fd, path = tempfile.mkstemp(dir=HERE, suffix=".tmp")
    with os.fdopen(fd, "w") as f:
        json.dump(data, f, indent=1, ensure_ascii=False, sort_keys=True)
        f.write("\n")
    os.replace(path, RESPONSES)


class Handler(BaseHTTPRequestHandler):
    def reply(self, status, body, kind="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", kind + "; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/":
            self.reply(200, open(PAGE, "rb").read(), "text/html")
        elif path == "/api/items":
            self.reply(200, open(ITEMS, "rb").read())
        elif path == "/api/responses":
            self.reply(200, json.dumps(load()).encode())
        else:
            self.reply(404, b"{}")

    def do_POST(self):
        if self.path != "/api/responses" or self.headers.get("Content-Type") != "application/json":
            self.reply(404, b"{}")
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with LOCK:
            data = load()
            now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
            for entry in body["entries"]:
                decision, comment = entry["decision"], entry["comment"].strip()
                assert decision in DECISIONS, decision
                if not decision and not comment:
                    data["responses"].pop(entry["id"], None)
                    continue
                data["responses"][entry["id"]] = {
                    "decision": decision,
                    "comment": comment,
                    "hash": entry["hash"],
                    "at": now,
                }
                if entry.get("by") == "claude":
                    data["responses"][entry["id"]]["by"] = "claude"
            save(data)
        self.reply(200, json.dumps(data).encode())

    def log_message(self, *args):
        pass


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"Law review on http://127.0.0.1:{port}/")
    print(f"Answers are saved to {RESPONSES}")
    server.serve_forever()


if __name__ == "__main__":
    main()

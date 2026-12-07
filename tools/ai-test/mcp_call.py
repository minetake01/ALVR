"""Minimal MCP stdio client for scripted checks of the metavr MCP server (incl. federated Meta XR
Operator tools). Agents normally call these tools directly; this exists for CI-style smoke tests.

    python tools/ai-test/mcp_call.py list
    python tools/ai-test/mcp_call.py call <tool> '<json args>' [<tool> '<json args>' ...]

Use the pseudo tool `sleep <seconds>` between calls to let a few frames run.

Image results are written to target/mcp_images/<tool>_<n>.png and their path is printed.
"""

import base64
import json
import os
import subprocess
import sys
import threading
import time
import queue

METAVR = os.path.expandvars(r"%USERPROFILE%\.metavr\bin\metavr.exe")
OUT_DIR = os.path.join(os.path.dirname(__file__), "..", "..", "target", "mcp_images")


class Client:
    def __init__(self):
        self.proc = subprocess.Popen(
            [METAVR, "mcp", "server", "--log-output", "none"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        self.lines = queue.Queue()
        threading.Thread(target=self._reader, daemon=True).start()
        self.next_id = 0
        self.request("initialize", {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "alvr-ai-test", "version": "0"},
        })
        self.notify("notifications/initialized")

    def _reader(self):
        for line in self.proc.stdout:
            self.lines.put(line)

    def notify(self, method, params=None):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        self.proc.stdin.write((json.dumps(msg) + "\n").encode())
        self.proc.stdin.flush()

    def request(self, method, params, timeout=120):
        self.next_id += 1
        msg = {"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params}
        self.proc.stdin.write((json.dumps(msg) + "\n").encode())
        self.proc.stdin.flush()
        while True:
            line = self.lines.get(timeout=timeout)
            try:
                reply = json.loads(line)
            except ValueError:
                continue
            if reply.get("id") == self.next_id:
                if "error" in reply:
                    raise RuntimeError(reply["error"])
                return reply["result"]

    def close(self):
        self.proc.stdin.close()
        self.proc.kill()


def print_result(tool, result, counter):
    for item in result.get("content", []):
        if item.get("type") == "image":
            os.makedirs(OUT_DIR, exist_ok=True)
            path = os.path.abspath(os.path.join(OUT_DIR, f"{tool}_{counter}.png"))
            with open(path, "wb") as f:
                f.write(base64.b64decode(item["data"]))
            print(f"[image] {path}")
        elif item.get("type") == "text":
            print(item["text"])
        else:
            print(json.dumps(item)[:2000])
    if result.get("isError"):
        print("[isError]")


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(2)
    client = Client()
    try:
        if sys.argv[1] == "list":
            tools = client.request("tools/list", {})["tools"]
            for t in tools:
                print(t["name"])
        elif sys.argv[1] == "call":
            args = sys.argv[2:]
            for n, (tool, raw) in enumerate(zip(args[0::2], args[1::2])):
                print(f"=== {tool} {raw}")
                if tool == "sleep":  # pseudo tool: sleep <seconds>
                    time.sleep(float(raw))
                    continue
                result = client.request("tools/call", {"name": tool, "arguments": json.loads(raw)})
                print_result(tool, result, n)
    finally:
        client.close()


if __name__ == "__main__":
    main()

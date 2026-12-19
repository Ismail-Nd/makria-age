"""Exercise discovery on a synthetic loopback MCP server, without Unreal or a model."""
import json
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

methods = []


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/mcp"
        assert "Authorization" not in self.headers
        message = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        method = message["method"]
        methods.append(method)
        if method == "initialize":
            self.send_response(200)
            self.send_header("Mcp-Session-Id", "local-test-session")
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({
                "jsonrpc": "2.0", "id": 1,
                "result": {"protocolVersion": "2025-06-18", "serverInfo": {"name": "fixture"}}
            }).encode())
            return
        assert self.headers["Mcp-Session-Id"] == "local-test-session"
        assert self.headers["Mcp-Protocol-Version"] == "2025-06-18"
        if method == "notifications/initialized":
            self.send_response(202)
            self.end_headers()
            return
        assert method == "tools/list"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"inspect"}]}}\n\n')


with HTTPServer(("127.0.0.1", 0), Handler) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        output = subprocess.check_output(
            ["target/debug/examples/unreal_probe", str(server.server_port)], timeout=15)
        assert json.loads(output)["tools"] == ["inspect"]
        assert methods == ["initialize", "notifications/initialized", "tools/list"]
        print("Discovery passed. No editor tools called.")
    finally:
        server.shutdown()

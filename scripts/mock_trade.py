"""A stand-in trade site for `poe2-pricer preview` and `check`, so the panel
can be looked at without sending GGG anything. It serves the repo's trade
fixtures: the league, stat and currency lists, a search finding RESULTS items
(default 1), and the recorded (anonymised) fetch.

    python scripts/mock_trade.py fixtures/http/trade 8765 [RESULTS]
    $env:POE2_PRICER_TRADE_URL = "http://127.0.0.1:8765"
    poe2-pricer --cache-dir <scratch dir> preview --file item.txt --out panel.png --hover 0

Use a scratch `--cache-dir`: the fixture stat list is cut down, and must not
replace the real one kept in the cache. Copy the cache's `icons` and `ninja`
folders into it for icons and prices.
"""
import json, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

root = Path(sys.argv[1])
port = int(sys.argv[2])
RESULTS = int(sys.argv[3]) if len(sys.argv) > 3 else 1

def body(name):
    return (root / name).read_bytes()

class Handler(BaseHTTPRequestHandler):
    def send(self, data, status=200):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("X-Rate-Limit-Policy", "mock")
        self.send_header("X-Rate-Limit-Rules", "Ip")
        self.send_header("X-Rate-Limit-Ip", "100:10:60")
        self.send_header("X-Rate-Limit-Ip-State", "1:10:0")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        p = self.path.split("?")[0]
        if p.endswith("/data/leagues"):
            return self.send(body("leagues.json"))
        if p.endswith("/data/stats"):
            return self.send(body("stats.json"))
        if p.endswith("/data/static"):
            return self.send(body("static.json"))
        if "/fetch/" in p:
            data = json.loads(body("fetch_recorded.json"))
            data["result"] = data["result"][:RESULTS]
            return self.send(json.dumps(data).encode())
        self.send(b'{"error":{"code":1,"message":"not mocked"}}', 404)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        ids = [f"id{i}" for i in range(RESULTS)]
        self.send(json.dumps({"id": "mock", "result": ids, "total": RESULTS}).encode())

    def log_message(self, *args):
        pass

HTTPServer(("127.0.0.1", port), Handler).serve_forever()

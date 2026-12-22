"""A made-up box for tests, on 127.0.0.1: python3 -I tools/mock_box.py PORT CERT KEY LOG (certificate and key from openssl)."""
import http.server, json, ssl, sys
port, cert, key, log = int(sys.argv[1]), *sys.argv[2:5]
listed, asked = {}, [0]
class Box(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def answer(self, code, body=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(code); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
        open(log, "a").write(f"{self.command} {self.path} {code}\n")
    def token(self): return (self.headers.get("Authorization") or "").removeprefix("Bearer ")
    def do_GET(self):
        if self.path == "/api/v1/device": return self.answer(200, {"name":"Mock","deviceType":"HSB2","firmwareVersion":"1"})
        self.answer(401, {"code": 2})
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        asked[0] += 1
        if asked[0] < 3: return self.answer(400, {"code": 16, "message": "Invalid State"})
        listed["42"] = "tok42"; self.answer(200, {"registrationId": "42", "accessToken": "tok42"})
    def do_DELETE(self):
        i = self.path.rsplit("/", 1)[1]
        if listed.get(i) == self.token(): del listed[i]; return self.answer(200)
        self.answer(401, {"code": 2})
s = http.server.ThreadingHTTPServer(("127.0.0.1", port), Box)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(cert, key); s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()

"""Made-up WiZ lamps for tests: JSON in UDP datagrams, as real lamps speak it.

    python3 tools/mock_wiz.py PORT [--plug] [--hosts A,B,C [--port 38899]] [--min-dim LEVEL] [--verified-only]

Each lamp has a UDP socket of its own, on 127.0.0.1 at PORT, PORT+1, PORT+2:
    0  aa0000000001  colour, on, scene 22 at 10 %
    1  aa0000000002  white tones, on, 2700 K at 60 %
    2  aa0000000003  colour, off, orange at 40 %
    3  aa0000000004  a plug, on; only with --plug
--hosts: one address of this computer for each lamp, all on the port of --port; for a network of its own. 127.0.0.x is always there.
--min-dim: the lowest brightness of the lamps, and what getModelConfig says (default 10)
--verified-only: as after /_test/refuse, from the start

Needs the openssl command. Prints "ready", then JSON lines:
    {"t": seconds, "who": "app", "do": "setPilot", "mac": ..., "params": ..., "ok": true|false, "changed": true|false}   every setPilot that reached a lamp
    {"t": ..., "who": "lamp", "do": "lost", "mac": ..., "what": "question"|"answer"|"power", "question": ...}            no answer to this; "power": it has none
    {"t": ..., "who": "test", "do": the last part of the path, "body": ...}                                            every command from below

Only for tests, over HTTPS on 127.0.0.1:PORT. "lamp" is the number or the MAC; without it all lamps are meant:
    GET  /_test/state    list of all lamps: what getPilot answers, and host, port, module, power
    POST /_test/light    {"lamp": ..., the params of a setPilot}         somebody else switches it
    POST /_test/lose     {"lamp": ..., "questions": N, "answers": N}     the next N datagrams get lost; an answer after the lamp has done it
    POST /_test/power    {"lamp": ..., "on": true|false}                 cut off, then lit again: 100 %, scene 11, whatever it was before
    POST /_test/refuse   {"lamp": ..., "active": true|false}             "only verified controls" in the WiZ app: each setPilot is refused
    POST /_test/late     {"lamp": ..., "ms": N}                          it obeys at once and answers late
    POST /_test/mac      {"lamp": ..., "mac": ...}                       another lamp has this address now
"""
import argparse, http.server, json, os, re, signal, socket, ssl, subprocess, sys, tempfile, threading, time

START, LOCK, LAMPS = time.monotonic(), threading.RLock(), []  # the lock guards every lamp and the output
MODULES = {"colour": "ESP01_SHRGB_03", "white": "ESP01_SHTW1C_31", "plug": "ESP10_SOCKET_06"}
COLOUR = ("r", "g", "b", "c", "w")
RANGES = {"temp": (2200, 6500), "sceneId": (1, 65535), "speed": (10, 200), **dict.fromkeys(COLOUR, (0, 255))}  # assumed: speed, no last scene
PARAMS = {"plug": {"state"}, "white": {"state", "dimming", "speed", "temp", "sceneId"}, "colour": {"state", "dimming", "speed", "temp", "sceneId", *COLOUR}}
HOME = [("aa0000000001", "colour", {"state": True, "sceneId": 11, "dimming": 30}),
        ("aa0000000002", "white", {"state": True, "temp": 2700, "dimming": 60}),
        ("aa0000000003", "colour", {"state": False, "r": 255, "g": 80, "b": 0, "dimming": 40}),
        ("aa0000000004", "plug", {"state": True})]


def say(who, do, **more):
    with LOCK: print(json.dumps({"t": round(time.monotonic() - START, 2), "who": who, "do": do, **more}), flush=True)


def count(value):
    if type(value) is not int or value < 0: raise ValueError(f"not a number from 0: {value!r}")
    return value


def yes_no(value):
    if not isinstance(value, bool): raise ValueError(f"not true or false: {value!r}")
    return value


class Lamp:
    """Every method is called with the lock held, except listen."""

    def __init__(self, mac, kind, params, address, args):
        self.mac, self.kind, self.address, self.least = mac, kind, address, args.min_dim
        self.lost = {"questions": 0, "answers": 0}
        self.late, self.refuses = 0, args.verified_only
        self.start()
        self.set(params)
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.socket.bind(address)

    def start(self):
        """It gets power. So a real one comes back, unless its owner has chosen something else in the WiZ app."""
        self.power, self.state, self.dimming, self.speed, self.look = True, True, 100, 100, {"sceneId": 11}

    def set(self, new):
        """Takes the params of a setPilot, all or nothing; ValueError if one of them is wrong."""
        if not isinstance(new, dict) or not new or set(new) - PARAMS[self.kind]: raise ValueError("params")
        looks = [keys for keys in (("sceneId",), ("temp",), COLOUR) if any(k in new for k in keys)]
        if len(looks) > 1: raise ValueError("scene, white tone and colour replace each other")  # assumed: not two of them at once
        for key, value in new.items():
            low, high = (self.least, 100) if key == "dimming" else RANGES.get(key, (0, 0))
            if key == "state": yes_no(value)
            elif type(value) is not int or not low <= value <= high: raise ValueError(key)
        # Without "state" everything but the speed (assumed) turns a dark lamp on.
        self.state = new.get("state", self.state or bool(looks) or "dimming" in new)
        self.dimming, self.speed = new.get("dimming", self.dimming), new.get("speed", self.speed)
        if looks: self.look = {k: new.get(k, 0) for k in looks[0]}

    # --- answers ---

    def pilot(self):
        now = {"mac": self.mac, "rssi": -50, "state": self.state}
        if self.kind == "plug": return now
        return now | ({**self.look, "speed": self.speed} if "sceneId" in self.look else {"sceneId": 0, **self.look}) | {"dimming": self.dimming}

    def system(self): return {"mac": self.mac, "homeId": 1000001, "roomId": 2000001, "moduleName": MODULES[self.kind], "fwVersion": "1.0.0"}
    def model(self): return {} if self.kind == "plug" else {"minDimLevel": self.least, "cctRange": [2200, 2700, 6500, 6500]}
    def row(self): return {**self.pilot(), "host": self.address[0], "port": self.address[1], "module": MODULES[self.kind], "power": self.power}

    def obey(self, params):
        before, ok = self.pilot(), not self.refuses
        try:
            if ok: self.set(params)
        except ValueError: ok = False
        say("app", "setPilot", mac=self.mac, params=params, ok=ok, changed=self.pilot() != before)
        return {"success": True} if ok else None

    def answer(self, question):
        def error(code, text): return {**head, "error": {"code": code, "message": text}}
        head = {"env": "pro"}
        if not isinstance(question, dict): return error(-32700, "Parse error")
        method = question.get("method")
        head = {"method": method, **{k: question[k] for k in ("id",) if k in question}, "env": "pro"}
        if method == "getPilot": result = self.pilot()
        elif method == "getSystemConfig": result = self.system()
        elif method == "getModelConfig": result = self.model()
        elif method == "setPilot": result = self.obey(question.get("params"))
        else: return error(-32601, "Method not found")
        return error(-32602, "Invalid params") if result is None else {**head, "result": result}

    # --- datagrams ---

    def loses(self, what, question):
        """Does this one get lost? "what" is question or answer."""
        if not self.power: what = "power"
        elif self.lost[what + "s"]: self.lost[what + "s"] -= 1
        else: return False
        say("lamp", "lost", mac=self.mac, what=what, question=question)
        return True

    def send(self, question, answer, who):
        with LOCK:
            if self.loses("answer", question): return
            try: self.socket.sendto(json.dumps(answer, separators=(",", ":")).encode(), who)
            except OSError: pass  # the network is gone

    def listen(self):
        while True:
            data, who = self.socket.recvfrom(4096)
            try: question = json.loads(data)
            except ValueError: question = data.decode(errors="replace")
            with LOCK:
                if self.loses("question", question): continue
                job = question, self.answer(question), who
                if not self.late:
                    self.send(*job)
                    continue
                timer = threading.Timer(self.late / 1000, self.send, job)
            timer.daemon = True
            timer.start()


def command(what, body):
    """Carries out one command of the test; LookupError or ValueError if it is wrong."""
    rest = dict(body)
    which = rest.pop("lamp", None)
    lamps = LAMPS if which is None else [LAMPS[which]] if type(which) is int else [l for l in LAMPS if l.mac == which]
    if not lamps: raise LookupError(f"no such lamp: {which!r}")
    if what == "light":
        if not all(l.power for l in lamps): raise ValueError("a lamp without power")
        for lamp in lamps: lamp.set(rest)
        return
    if what == "mac" and len(lamps) > 1: raise ValueError("which lamp?")
    if what == "mac" and not re.fullmatch("[0-9a-f]{12}", str(rest.get("mac"))): raise ValueError("mac: 12 hex digits in lower case")
    keys = {"lose": {"questions", "answers"}, "power": {"on"}, "refuse": {"active"}, "late": {"ms"}, "mac": {"mac"}}[what]
    if not rest or set(rest) - keys: raise ValueError(f"wanted: {sorted(keys)}")
    for lamp in lamps:
        if what == "lose": lamp.lost.update({k: count(n) for k, n in rest.items()})
        elif what == "refuse": lamp.refuses = yes_no(rest["active"])
        elif what == "late": lamp.late = count(rest["ms"])
        elif what == "mac": lamp.mac = rest["mac"]
        elif not yes_no(rest["on"]): lamp.power = lamp.state = False
        elif not lamp.power: lamp.start()


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version, timeout, wbufsize, disable_nagle_algorithm = "HTTP/1.1", 60, 65536, True

    def log_message(self, *_): pass

    def answer(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path != "/_test/state": return self.answer(404, {"error": "Not Found"})
        with LOCK: rows = [lamp.row() for lamp in LAMPS]
        self.answer(200, rows)

    def do_POST(self):
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        what = re.fullmatch("/_test/(light|lose|power|refuse|late|mac)", self.path)
        if not what: return self.answer(404, {"error": "Not Found"})
        try:
            body = json.loads(data)
            if not isinstance(body, dict): raise ValueError("not a JSON object")
            with LOCK:
                command(what[1], body)
                say("test", what[1], body=body)
        except (LookupError, ValueError) as e: return self.answer(400, {"error": str(e)})
        self.answer(200, {"ok": True})


class Server(http.server.ThreadingHTTPServer):
    daemon_threads, request_queue_size = True, 64

    def handle_error(self, request, address):
        if not isinstance(sys.exception(), OSError): super().handle_error(request, address)  # a client that hangs up is no error


def certificate():
    """A server context with a fresh self-signed certificate; the files are gone afterwards."""
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    with tempfile.TemporaryDirectory() as folder:
        cert, key = os.path.join(folder, "cert.pem"), os.path.join(folder, "key.pem")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "30",
                        "-subj", "/O=Mock/CN=wiz", "-keyout", key, "-out", cert], check=True, capture_output=True)
        context.load_cert_chain(cert, key)
    return context


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("port", type=int, metavar="PORT")
    parser.add_argument("--plug", action="store_true")
    parser.add_argument("--hosts", type=lambda text: text.split(","), metavar="A,B,C")
    parser.add_argument("--port", type=int, default=38899, dest="same", metavar="PORT")
    parser.add_argument("--min-dim", type=int, default=10, metavar="LEVEL")
    parser.add_argument("--verified-only", action="store_true")
    args = parser.parse_args()
    home = HOME if args.plug else HOME[:3]
    if args.hosts and len(args.hosts) != len(home): parser.error(f"--hosts needs {len(home)} addresses")
    if not 1 <= args.min_dim <= 10: parser.error("--min-dim is 1 to 10")
    places = [(host, args.same) for host in args.hosts] if args.hosts else [("127.0.0.1", args.port + i) for i in range(len(home))]
    LAMPS.extend(Lamp(*lamp, place, args) for lamp, place in zip(home, places))
    server = Server(("127.0.0.1", args.port), Handler)
    server.socket = certificate().wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    print("ready", flush=True)
    for lamp in LAMPS: threading.Thread(target=lamp.listen, daemon=True).start()
    try: server.serve_forever()
    except KeyboardInterrupt: pass
    finally:
        server.server_close()
        LOCK.acquire()  # no thread is in the middle of a line when the program ends


if __name__ == "__main__":
    main()

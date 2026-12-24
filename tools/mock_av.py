"""Four made-up AV devices for tests, on 127.0.0.1 only: a Lyngdorf processor, a Denon/Marantz receiver, a Dune media player, a Sync Box 8K.

    python3 tools/mock_av.py --lyngdorf PORT --denon PORT --dune PORT --box PORT [--boot SECONDS] [--on]
        [--lyngdorf-deep] [--dune-deep] [--denon-zone2] [--picture] [--bridge https://127.0.0.1:PORT]

Only the devices whose option is given exist. They start in standby (with --on: on; a "deep" device always starts on).
--boot            seconds until a device that was switched on reports "on" (default 2)
--lyngdorf-deep, --dune-deep   no network standby: while the device is off it does not listen, so nothing here can wake it
--denon-zone2     the receiver starts with zone 2 on
--picture         the box always sees a picture; without it, 2 s after the Dune is on
--bridge          tell the made-up bridge when the box starts or stops streaming (POST /_test/stream)

Prints "ready" when all ports listen, then one JSON line per command and change:
{"t": seconds, "who": "lyngdorf|denon|dune|box", "do": "connect|disconnect|command|ignored|lost|change|...", ...}.
On the box's port, without token: GET /_test/state, POST /_test/box {"connectionState", "contentSpecs", or anything PUT /execution takes}.
"""
import argparse, copy, http.server, json, os, queue, re, signal, socket, socketserver, ssl, subprocess, tempfile, threading, time
import urllib.parse, urllib.request
from xml.sax.saxutils import quoteattr

HOST = "127.0.0.1"
START = time.monotonic()
LOCK = threading.RLock()                # guards every state and the output
CHANGED = threading.Condition(LOCK)
ENDINGS = {signal.SIGTERM, signal.SIGINT}


def say(who, do, **more):
    with LOCK:
        try:
            print(json.dumps({"t": round(time.monotonic() - START, 2), "who": who, "do": do, **more}), flush=True)
        except OSError:
            pass                        # nobody reads the output any more


def spawn(work, *args):
    threading.Thread(target=work, args=args, daemon=True).start()


def later(seconds, work):
    def run():
        with LOCK:
            work()
    timer = threading.Timer(seconds, run)
    timer.daemon = True
    timer.start()


def hang_up(sock):
    """Ends a socket so that a thread waiting on it wakes up; past any TLS layer, as when the power goes."""
    try:
        socket.socket.shutdown(sock, socket.SHUT_RDWR)
    except OSError:
        pass


class Switch:
    """Something that is on or off and may need time to get there; a new order replaces the one under way."""
    def __init__(self, on):
        self.on = self.goal = on
        self.turn = 0

    def go(self, goal, delay, work):
        """Returns True when the order starts a change; `work` runs when the change is done."""
        if goal == self.goal:
            return False
        self.goal = goal
        self.turn += 1
        turn = self.turn
        if goal == self.on:
            return False

        def arrive():
            if turn == self.turn:
                self.on = goal
                work()
        later(delay, arrive) if delay else arrive()
        return True


# ---------------------------------------------------------------- text over TCP

class Link:
    """One connection of a text device."""
    def __init__(self, sock):
        self.sock, self.verb, self.credit, self.last = sock, 0, 16.0, 0.0

    def send(self, *lines):
        try:
            self.sock.sendall("".join(line + "\r" for line in lines).encode("ascii"))
        except OSError:
            pass                        # the reading side notices


class TextDevice:
    """Commands and replies end with CR."""
    who, one_at_a_time = "", False

    def __init__(self, port):
        self.port, self.links, self.listening = port, set(), False

    def listen(self):
        self.door = socket.create_server((HOST, self.port), backlog=8)
        self.listening = True
        spawn(self.accept, self.door)

    def accept(self, door):
        while True:
            try:
                sock, _ = door.accept()
            except OSError:
                return                  # not listening any more
            if self.one_at_a_time:
                self.serve(sock)
            else:
                spawn(self.serve, sock)

    def serve(self, sock):
        sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        link, rest = Link(sock), b""
        with LOCK:
            self.links.add(link)
            say(self.who, "connect")
        try:
            while data := sock.recv(4096):
                *lines, rest = (rest + data).split(b"\r")
                with LOCK:
                    for line in lines:
                        if line := line.decode("ascii", "replace").strip():
                            self.command(link, line)
        except OSError:
            pass
        with LOCK:
            self.links.discard(link)
            say(self.who, "disconnect")
        sock.close()

    def silence(self):
        """Off without network standby: no connection, no open port."""
        self.listening = False
        hang_up(self.door)
        self.door.close()
        for link in self.links:
            hang_up(link.sock)
        say(self.who, "not listening")


class Lyngdorf(TextDevice):
    who = "lyngdorf"
    SOURCES = ["TV", "Media Player", "Console", "Radio"]
    VOLUME, ZONE2_VOLUME = -300, -500   # tenths of a dB; the volume it wakes up with
    SETTINGS = {"VERB": range(3), "SRC": range(len(SOURCES)), "VOL": range(-999, 241)}

    def __init__(self, port, on, deep, boot):
        super().__init__(port)
        self.power, self.deep, self.boot = Switch(on or deep), deep, boot
        self.src, self.vol = 0, self.VOLUME

    def state(self):
        return {"on": self.power.on, "src": self.src, "vol": self.vol, "listening": self.listening}

    def source(self, n):
        return f'!SRC({n})"{self.SOURCES[n]}"'

    def push(self, *lines):
        for link in self.links:
            if link.verb:
                link.send(*lines)

    def switch(self, on):
        if self.power.go(on, self.boot if on else 0.5, self.switched) and on:
            turn = self.power.turn
            later(self.boot / 2, lambda: turn == self.power.turn and self.warm_up())

    def warm_up(self):
        if not self.power.on:
            if self.vol != self.VOLUME:
                self.vol = self.VOLUME
                say(self.who, "change", vol=self.vol)
            self.push("!POWERZONE2(0)", f"!ZVOL({self.ZONE2_VOLUME})", f"!VOL({self.vol})")

    def switched(self):
        say(self.who, "change", on=self.power.on)
        self.push(f"!POWER({int(self.power.on)})")
        if self.deep and not self.power.on:
            self.silence()

    def command(self, link, line):
        # What stands before the last "!" is not a finished command: "!!!POWERONMAIN" works, "!VOL(1)x!PING?" is a ping.
        _, mark, word = line.rpartition("!")
        now = time.monotonic()
        link.credit = min(16.0, link.credit + (now - link.last) / 0.05)
        link.last = now
        if link.credit < 1:             # more than 16 commands in a burst: the rest is dropped
            return say(self.who, "lost", command=line, why="more than 16 commands in a burst")
        link.credit -= 1
        answers = {
            "POWER?": [f"!POWER({int(self.power.on)})"],
            "POWERZONE2?": ["!POWERZONE2(0)"],
            "DEVICE?": ["!DEVICE(MOCK)"],
            "STANDBYLEVEL?": [f"!STANDBYLEVEL({int(not self.deep)})"],
            "VERB?": [f"!VERB({link.verb})"],
            "SRC?": [self.source(self.src)],
            "SRCS?": [f"!SRCCOUNT({len(self.SOURCES)})"] + [self.source(n) for n in range(len(self.SOURCES))],
            "VOL?": [f"!VOL({self.vol})"],
            "ZVOL?": [f"!ZVOL({self.ZONE2_VOLUME})"],
            "PING?": ["!PONG"],
        }
        setting = re.fullmatch(r"(VERB|SRC|VOL)\((-?\d{1,3})\)", word)
        name, value = (setting[1], int(setting[2])) if setting else (word, 0)
        known = value in self.SETTINGS[name] if setting else name in answers or name in ("POWERONMAIN", "POWEROFFMAIN")
        if not mark or not known:
            return say(self.who, "ignored", command=line)
        say(self.who, "command", command="!" + word)
        if link.verb == 2:
            link.send("#" + word)
        if name in answers:
            link.send(*answers[name])
        elif name == "VERB":
            link.verb = value
        elif name == "SRC":
            if value != self.src:
                self.src = value
                say(self.who, "change", src=value)
                self.push(self.source(value))
            self.switch(True)           # selecting a source wakes the main zone
        elif name == "VOL":
            if not self.power.on:
                say(self.who, "ignored", command="!" + word, why="standby")
            elif value != self.vol:
                self.vol = value
                say(self.who, "change", vol=value)
                self.push(f"!VOL({value})")
        else:
            self.switch(name == "POWERONMAIN")


class Denon(TextDevice):
    who, one_at_a_time = "denon", True
    GAP = 0.045                         # 50 ms in the protocol; 5 ms are left to the scheduling of this computer

    def __init__(self, port, on, zone2, boot):
        super().__init__(port)
        self.zones = {"ZM": Switch(on), "Z2": Switch(zone2)}
        self.boot, self.quiet_until, self.last = boot, 0.0, 0.0

    def power(self):
        return "PWON" if any(zone.on for zone in self.zones.values()) else "PWSTANDBY"

    def state(self):
        return {"on": self.power() == "PWON", "main": self.zones["ZM"].on, "zone2": self.zones["Z2"].on,
                "listening": self.listening}

    def switch(self, name, on):
        def switched():
            events = [name + ("ON" if on else "OFF")]
            if not any(zone.on for other, zone in self.zones.items() if other != name):
                events.insert(0 if on else 1, self.power())     # the first zone on, or the last one off
            say(self.who, "change", main=self.zones["ZM"].on, zone2=self.zones["Z2"].on, power=self.power())
            for link in self.links:
                link.send(*events)
        self.zones[name].go(on, self.boot if on else 0, switched)

    def command(self, link, line):
        now = time.monotonic()
        gap, self.last = now - self.last, now
        if now < self.quiet_until:
            return say(self.who, "lost", command=line, why="less than 1 s after PWON")
        if gap < self.GAP:
            return say(self.who, "lost", command=line, why="less than 50 ms after the command before")
        zone, rest = line[:2], line[2:]
        answers = {"PW?": [self.power()], "SI?": ["SIMPLAY"], "MV?": ["MV50", "MVMAX 98"]}
        if zone in self.zones:
            shown = zone + ("ON" if self.zones[zone].on else "OFF")
            answers[zone + "?"] = [shown] if zone == "ZM" else [shown, "Z2MPLAY", "Z240"]
        if line in answers:
            say(self.who, "command", command=line)
            link.send(*answers[line])
        elif line in ("PWON", "PWSTANDBY") or zone in self.zones and rest in ("ON", "OFF"):
            say(self.who, "command", command=line)
            if line == "PWON":
                self.quiet_until = now + 1
            if zone == "PW":            # zone 2 keeps its state, also when that keeps the receiver on
                self.switch("ZM", rest == "ON")
            else:
                self.switch(zone, rest == "ON")
        else:
            say(self.who, "ignored", command=line)


# ---------------------------------------------------------------- HTTP

class Web(http.server.ThreadingHTTPServer):
    allow_reuse_port = False            # a second program on the same port must fail

    def __init__(self, device, handler, tls=None):
        self.device, self.tls, self.socks = device, tls, set()
        super().__init__((HOST, device.port), handler)
        spawn(self.serve_forever, 0.05)

    def server_bind(self):
        socketserver.TCPServer.server_bind(self)    # HTTPServer would look up the name of the address
        self.server_name, self.server_port = HOST, self.device.port

    def finish_request(self, sock, address):
        """Runs in the connection's own thread, so a slow TLS handshake holds up nobody else."""
        if self.tls:
            try:
                sock.settimeout(10)
                sock = self.tls.wrap_socket(sock, server_side=True)
                sock.settimeout(None)
            except OSError as error:
                return say(self.device.who, "no TLS", why=str(error))
        with LOCK:
            self.socks.add(sock)
        try:
            super().finish_request(sock, address)
        finally:
            with LOCK:
                self.socks.discard(sock)
            hang_up(sock)
            sock.close()

    def handle_error(self, request, address):
        pass                            # the other side went away

    def silence(self):
        self.shutdown()
        self.server_close()
        for sock in self.socks:
            hang_up(sock)
        say(self.device.who, "not listening")


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True
    server_version, sys_version = "mock", ""

    def log_message(self, *args):
        pass

    def reply(self, code, data=b"", kind="application/json", close=False):
        self.send_response(code)
        if data:
            self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        if close:
            self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)


class DuneHandler(Handler):
    def do_GET(self):
        address = urllib.parse.urlsplit(self.path)
        if address.path != "/cgi-bin/do":
            say("dune", "ignored", command=self.path)
            return self.reply(404, close=True)
        query = dict(urllib.parse.parse_qsl(address.query, keep_blank_values=True))
        result = self.server.device.run(query)
        if query.get("result_syntax") == "json":
            return self.reply(200, json.dumps(result).encode(), close=True)
        params = "".join(f"<param name={quoteattr(k)} value={quoteattr(v)}/>\n" for k, v in result.items())
        self.reply(200, f'<?xml version="1.0" ?>\n<command_result>\n{params}</command_result>\n'.encode(), "text/xml", True)


class Dune:
    who = "dune"
    POWER_ON, POWER_OFF, POWER_TOGGLE = "A05FBF00", "A15EBF00", "BC43BF00"

    def __init__(self, port, on, deep, boot):
        self.port, self.deep, self.boot, self.turn, self.listening = port, deep, boot, 0, False
        self.player = self.goal = "navigator" if on or deep else "standby"
        self.watcher = lambda on: None  # the box, when it is there: a picture comes or goes

    def listen(self):
        self.web = Web(self, DuneHandler)
        self.listening = True

    def state(self):
        return {"on": self.player != "standby", "player_state": self.player, "listening": self.listening}

    def go(self, goal):
        before, self.goal = self.goal, goal
        if goal == "standby" or self.player != "standby":
            self.turn += 1
            self.enter(goal)
        elif before == "standby":       # else it is starting already and ends in the new goal
            self.turn += 1
            turn = self.turn
            later(self.boot, lambda: turn == self.turn and self.enter(self.goal))

    def enter(self, player):
        if player == self.player:
            return
        was_on, self.player = self.player != "standby", player
        on = player != "standby"
        say(self.who, "change", player_state=player)
        CHANGED.notify_all()
        if on != was_on:
            self.watcher(on)
        if self.deep and not on:
            later(0.2, self.silence)    # after the answer to the command

    def silence(self):
        self.listening = False
        self.web.silence()

    def run(self, query):
        """Carries out one command and gives the parameters of the answer."""
        cmd, code, timeout = query.get("cmd", ""), query.get("ir_code", "").upper(), query.get("timeout", "20")
        status, kind, text = "ok", "", ""
        with LOCK:
            say(self.who, "command", command=cmd, **({"ir_code": code} if code else {}))
            goals = {"main_screen": "navigator", "black_screen": "black_screen", "standby": "standby"}
            if cmd not in ("status", "ir_code", *goals):
                status, kind, text = "failed", "unknown_command", f"unknown command: {cmd}"
            elif not re.fullmatch("[1-9][0-9]{0,4}", timeout):
                status, kind, text = "failed", "invalid_parameters", "timeout must be a number of seconds, 1 or more"
            elif cmd == "ir_code" and not re.fullmatch("[0-9A-F]{8}", code):
                status, kind, text = "failed", "invalid_parameters", "ir_code must be 8 hexadecimal digits"
            elif cmd == "ir_code":      # a key press: answered at once, not when its effect is there
                if code == self.POWER_OFF or code == self.POWER_TOGGLE and self.goal != "standby":
                    self.go("standby")
                elif code in (self.POWER_ON, self.POWER_TOGGLE) and self.goal == "standby":
                    self.go("navigator")
            elif cmd in goals:          # answered when done, or with "timeout" while it goes on
                goal = goals[cmd]
                self.go(goal)
                if not CHANGED.wait_for(lambda: self.player == goal or self.goal != goal, int(timeout)):
                    status = "timeout"
                elif self.player != goal:
                    status, kind, text = "failed", "operation_failed", "another command came in between"
            result = {"protocol_version": "5", "command_status": status, "player_state": self.player}
            if kind:
                result |= {"error_kind": kind, "error_description": text}
            return result | {"product_id": "mock", "product_name": "MOCK Player", "firmware_version": "mock",
                             "serial_number": "0000-0000"}


class Refused(Exception):
    pass


class BoxHandler(Handler):
    def do_GET(self): self.work()
    def do_PUT(self): self.work()
    def do_POST(self): self.work()
    def do_DELETE(self): self.work()

    def work(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path = urllib.parse.urlsplit(self.path).path.rstrip("/")
        token = (self.headers.get("Authorization") or "").removeprefix("Bearer ")
        try:
            body = json.loads(raw) if raw else None
        except ValueError:
            body = raw.decode("utf-8", "replace")   # no object, so refused where a body is needed
        with LOCK:
            code, answer = self.server.device.run(self.command, path, token, body)
            data = b"" if answer is None else json.dumps(answer).encode()
            say("box", "command", command=f"{self.command} {path}", answer=code, **({"body": body} if raw else {}))
        self.reply(code, data)


class Box:
    who = "box"
    SYNC = ("video", "game", "music")
    INPUTS = ("input1", "input2", "input3", "input4")
    LEVELS = ("subtle", "moderate", "high", "intense")
    NO_PICTURE, PICTURE = "0 x 0 @ 0 - SDR", "3840 x 2160 @ 60000 - HDR10"
    ID = "C43200000001"

    def __init__(self, port, on, picture, bridge):
        self.port, self.always, self.asked, self.registered, self.listening = port, picture, 0, True, False
        self.forced = None              # a connection state set by a test, kept until it fits again or a restart
        self.others, self.told = {}, queue.Queue() if bridge else None
        self.device = {
            "name": "Mock Sync Box", "deviceType": "HSB2", "uniqueId": self.ID, "ipAddress": HOST, "apiLevel": 10,
            "firmwareVersion": "3.6.0", "buildNumber": 1, "updatableFirmwareVersion": None, "updatableBuildNumber": None,
            "update": {"autoUpdateEnabled": True, "autoUpdateTime": 10}, "action": "none", "termsAgreed": True,
            "wifiState": "wan", "ledMode": 1, "pushlink": "idle"}
        self.hue = {
            "bridgeUniqueId": "001788FFFE000001", "bridgeIpAddress": HOST, "connectionState": "connected", "groupId": "200",
            "groups": {"200": {"name": "TV area", "numLights": 4, "active": False, "owner": None}}}
        self.execution = {
            "mode": "passthrough" if on else "powersave", "lastSyncMode": "video", "syncActive": False, "hdmiActive": on,
            "hdmiSource": "input1", "hueTarget": "groups/200", "brightness": 100,
            "video": {"intensity": "moderate", "backgroundLighting": True},
            "game": {"intensity": "high", "backgroundLighting": True},
            "music": {"intensity": "high", "palette": "melancholicEnergetic"}}
        self.hdmi = {
            name: {"name": f"HDMI {name[-1]}", "type": "generic", "status": "unplugged", "lastSyncMode": "video"}
            for name in self.INPUTS}
        self.hdmi["output"] = {"name": "HDMI Out", "type": "generic", "status": "linked", "lastSyncMode": "video"}
        self.hdmi["contentSpecs"] = self.PICTURE if picture else self.NO_PICTURE
        self.hdmi["videoSyncSupported"] = self.hdmi["audioSyncSupported"] = True
        self.behavior = {
            "inactivePowersave": 20, "cecPowersave": 1, "usbPowersave": 1, "hpdInputSwitch": 1, "arcBypassMode": 0,
            **{name: {"cecInputSwitch": 1, "linkAutoSync": 0, "hpdInputPortSwitch": 1} for name in self.INPUTS}}
        self.shown = self.summary()
        self.tls = certificate(self.ID)
        if bridge:
            spawn(self.tell_bridge, bridge.rstrip("/") + "/_test/stream")

    def listen(self):
        self.web = Web(self, BoxHandler, self.tls)
        self.listening = True

    def summary(self):
        e = self.execution
        plain = {key: value for key, value in e.items() if not isinstance(value, dict)}
        parts = {f"{mode}.{key}": value for mode in self.SYNC for key, value in e[mode].items()}
        return {**plain, **parts, "connectionState": self.hue["connectionState"], "contentSpecs": self.hdmi["contentSpecs"]}

    def state(self):
        return {"on": self.execution["mode"] != "powersave", **self.summary(), "listening": self.listening}

    def settle(self):
        """After every change: brings the connection state in line, reports what is different, tells the bridge."""
        natural = "streaming" if self.execution["syncActive"] else "connected"
        if self.forced == natural:
            self.forced = None
        self.hue["connectionState"] = self.forced or natural
        streaming = self.hue["connectionState"] == "streaming"
        group = self.hue["groups"][self.hue["groupId"]]
        group["owner"] = self.device["name"] if streaming else None
        if group["active"] != streaming:
            group["active"] = streaming
            if self.told:
                self.told.put(streaming)
        now = self.summary()
        different = {key: value for key, value in now.items() if value != self.shown[key]}
        self.shown = now
        if different:
            say(self.who, "change", **different)

    def tell_bridge(self, url):
        """One thread, so the messages keep their order."""
        plain = ssl.create_default_context()
        plain.check_hostname, plain.verify_mode = False, ssl.CERT_NONE
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=plain))
        while True:
            active = self.told.get()
            try:
                opener.open(urllib.request.Request(url, json.dumps({"active": active}).encode(),
                                                   {"Content-Type": "application/json"}), timeout=3).close()
                say(self.who, "bridge told", active=active)
            except (OSError, ValueError) as error:
                say(self.who, "bridge not told", active=active, why=str(error))

    def plug_in(self, dune):
        """The player is at input 1. A picture needs 2 s after it is on, and is gone at once; at the start it is there."""
        picture = Switch(dune.player != "standby")

        def show():
            self.hdmi["input1"]["status"] = "linked" if picture.on else "plugged"
            self.hdmi["contentSpecs"] = self.PICTURE if picture.on or self.always else self.NO_PICTURE

        def switched():
            show()
            self.settle()
        dune.watcher = lambda on: picture.go(on, 2 if on else 0, switched)
        show()
        self.shown = self.summary()

    # ---- commands

    def check(self, body):
        """Raises Refused unless every part of the body is something PUT /execution takes."""
        yes_no = lambda v: isinstance(v, bool)
        level = lambda v: v in self.LEVELS
        picture = {"intensity": level, "backgroundLighting": yes_no}
        rules = {
            "mode": lambda v: v in ("powersave", "passthrough", *self.SYNC), "syncActive": yes_no, "hdmiActive": yes_no,
            "hdmiSource": lambda v: v in self.INPUTS, "hueTarget": lambda v: isinstance(v, str),
            "brightness": lambda v: type(v) is int and 0 <= v <= 200,
            "video": picture, "game": picture, "music": {"intensity": level, "palette": lambda v: isinstance(v, str)}}

        def walk(value, rule, name):
            if callable(rule):
                if not rule(value):
                    raise Refused(f"Invalid value: {name}")
            elif not isinstance(value, dict) or not value:
                raise Refused(f"Invalid value: {name}")
            else:
                for key, part in value.items():
                    if key not in rule:
                        raise Refused(f"Unknown key: {name}.{key}")
                    walk(part, rule[key], f"{name}.{key}")
        walk(body, rules, "execution")

    def execute(self, body):
        e = self.execution
        for key in ("hueTarget", "brightness"):
            e[key] = body.get(key, e[key])
        for mode in self.SYNC:
            e[mode].update(body.get(mode, {}))
        if "hdmiSource" in body:
            e["hdmiSource"] = body["hdmiSource"]
            if not e["syncActive"]:
                e["lastSyncMode"] = self.hdmi[e["hdmiSource"]]["lastSyncMode"]
        if "hdmiActive" in body and body["hdmiActive"] != e["hdmiActive"]:
            e["mode"] = "passthrough" if body["hdmiActive"] else "powersave"
        if "mode" in body:
            e["mode"] = body["mode"]
        if e["mode"] in self.SYNC:
            e["lastSyncMode"] = e["mode"]
        if body.get("syncActive") is True and e["mode"] not in self.SYNC:
            e["mode"] = e["lastSyncMode"]
        if body.get("syncActive") is False and e["mode"] in self.SYNC:
            e["mode"] = "passthrough"
        e["syncActive"], e["hdmiActive"] = e["mode"] in self.SYNC, e["mode"] != "powersave"
        if e["syncActive"]:
            self.hdmi[e["hdmiSource"]]["lastSyncMode"] = e["mode"]
        self.settle()

    def restart(self):
        def down():
            if not self.listening:
                return
            self.listening = False
            self.web.silence()
            self.forced = None
            self.execute({"syncActive": False})     # a restarted box streams nothing
            later(3, up)

        def up():
            self.listen()
            say(self.who, "listening")
        later(0.1, down)                # after the answer

    def run(self, method, path, token, body):
        """Gives (HTTP status, JSON body or None) for one request."""
        try:
            if path.startswith("/_test/"):
                return self.run_test(method, path, body)
            if path != "/api/v1" and not path.startswith("/api/v1/"):
                return 404, {"code": 1, "message": "Invalid URI Path"}
            parts = path.split("/")[3:]
            known = self.registered and token == "tok42"
            if method == "GET" and parts == ["device"] and not known:
                return 200, {key: self.device[key] for key in
                             ("name", "deviceType", "uniqueId", "ipAddress", "apiLevel", "firmwareVersion")}
            if method == "POST" and parts == ["registrations"]:
                self.asked += 1
                if self.asked < 3:
                    return 400, {"code": 16, "message": "Invalid State"}
                self.registered = True
                return 200, {"registrationId": "42", "accessToken": "tok42"}
            if not known:
                return 401, {"code": 2, "message": "Authentication failed"}
            if method == "GET":
                return self.read(parts)
            if method == "DELETE" and parts == ["registrations", "42"]:
                self.registered = False
                return 200, None
            if method == "PUT" and parts == ["execution"]:
                self.check(body)
                self.execute(body)
                return 200, None
            if method == "PUT" and parts == ["device"]:
                if body != {"action": "doSoftwareRestart"}:
                    raise Refused("Only the action doSoftwareRestart is made up here")
                self.restart()
                return 200, None
            return 404, {"code": 1, "message": "Invalid URI Path"}
        except Refused as refused:
            return 400, {"code": 12, "message": str(refused)}

    def read(self, parts):
        node = {"device": self.device, "hue": self.hue, "execution": self.execution, "hdmi": self.hdmi,
                "behavior": self.behavior, "registrations": {"42": {"appName": "mock", "instanceName": "mock"}}}
        for part in parts:
            node = node.get(part) if isinstance(node, dict) else None
        if not isinstance(node, dict):
            return 404, {"code": 1, "message": "Invalid URI Path"}
        return 200, copy.deepcopy(node)

    def run_test(self, method, path, body):
        if (method, path) == ("GET", "/_test/state"):
            return 200, {name: self.others[name].state() if name in self.others else None
                         for name in ("lyngdorf", "denon", "dune", "box")}
        if (method, path) != ("POST", "/_test/box"):
            return 404, {"code": 1, "message": "Invalid URI Path"}
        if not isinstance(body, dict):
            raise Refused("A JSON object is needed")
        rest = dict(body)
        connection, specs = rest.pop("connectionState", None), rest.pop("contentSpecs", None)
        if any(value is not None and not isinstance(value, str) for value in (connection, specs)):
            raise Refused("connectionState and contentSpecs are texts")
        if rest:
            self.check(rest)
        self.forced = connection or self.forced
        self.hdmi["contentSpecs"] = specs or self.hdmi["contentSpecs"]
        self.execute(rest)
        return 200, None


def certificate(name):
    """A fresh self-signed certificate for this run; the files are gone as soon as they are loaded."""
    with tempfile.TemporaryDirectory() as folder:
        key, cert, conf = (os.path.join(folder, part) for part in ("key", "cert", "conf"))
        with open(conf, "w") as file:
            file.write(f"[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n[dn]\nCN={name}\n"
                       "[ext]\nbasicConstraints=critical,CA:FALSE\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
                        "-config", conf, "-keyout", key, "-out", cert, "-days", "30"], check=True, capture_output=True)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        return context


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("lyngdorf", "denon", "dune", "box"):
        parser.add_argument("--" + name, type=int, metavar="PORT")
    parser.add_argument("--boot", type=float, default=2, metavar="SECONDS")
    for name in ("on", "lyngdorf-deep", "dune-deep", "denon-zone2", "picture"):
        parser.add_argument("--" + name, action="store_true")
    parser.add_argument("--bridge", metavar="URL")
    a = parser.parse_args()
    signal.pthread_sigmask(signal.SIG_BLOCK, ENDINGS)   # before any thread starts, so that only main() gets them
    if a.bridge and urllib.parse.urlsplit(a.bridge).hostname not in (HOST, "localhost"):
        parser.error("--bridge must be on 127.0.0.1")
    devices = {}
    if a.lyngdorf:
        devices["lyngdorf"] = Lyngdorf(a.lyngdorf, a.on, a.lyngdorf_deep, a.boot)
    if a.denon:
        devices["denon"] = Denon(a.denon, a.on, a.denon_zone2, a.boot)
    if a.dune:
        devices["dune"] = Dune(a.dune, a.on, a.dune_deep, a.boot)
    if a.box:
        box = devices["box"] = Box(a.box, a.on, a.picture, a.bridge)
        box.others = devices
        if a.dune:
            box.plug_in(devices["dune"])
    if not devices:
        parser.error("name at least one device")
    with LOCK:                          # nothing is printed before "ready"
        for device in devices.values():
            device.listen()
        print("ready", flush=True)
    signal.sigwait(ENDINGS)
    LOCK.acquire()                      # no thread is in the middle of a line when the program ends


if __name__ == "__main__":
    main()

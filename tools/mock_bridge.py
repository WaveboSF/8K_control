"""A made-up Hue Bridge for tests, on 127.0.0.1 only: the local CLIP API v2 over HTTPS, with pairing.

    python3 tools/mock_bridge.py PORT [--name "Bridge A"] [--id 001788FFFE000001] [--button SECONDS] [--rooms a|b|c] [--area NAME] [--keep]

Needs the openssl command (new self-signed certificate at every start, common name = bridge id in lower case).
Prints "ready", then one JSON line for every command it receives and every change it makes itself.
--button: the link button counts as pressed from SECONDS after the first pairing request, for 30 s; a request
after that starts the wait again. Keys live as long as the process.
--keep: after streaming the lamps are as before; else the bridge turns them all on, bright and white. A slow change of brightness is reported on its way.

Only for tests, without a key:
    GET  /_test/state    list of all lights: id, name, on, brightness, mirek, xy, mode
    POST /_test/stream   {"active": true|false}                             the Sync Box starts or stops streaming
    POST /_test/room     {}                                                 somebody puts all lamps into a new room
    POST /_test/forget   {}                                                 every key is forgotten
    POST /_test/light    {"id" or "name": ..., "on": ..., "brightness": ...}  somebody uses a wall switch
"""
import argparse, collections, http.server, json, os, re, secrets, signal, ssl, subprocess, sys, tempfile, threading, time, uuid

START, SAY = time.monotonic(), threading.Lock()
WARM = 366            # mirek; what the bridge writes when streaming ends
AFTER_STREAM = 0.4    # seconds
LIMITS = {"light": 12, "grouped_light": 3, "scene": 3, "smart_scene": 3}  # PUTs within one second; one more gets a 429
GAMUT = {"red": {"x": 0.6915, "y": 0.3083}, "green": {"x": 0.17, "y": 0.7}, "blue": {"x": 0.1532, "y": 0.0475}}
PATHS = {"on": ".on.on", "dimming": ".dimming.brightness", "color_temperature": ".color_temperature.mirek", "color": ".color.xy", "gradient": ".gradient"}
TYPES = {"bridge", "bridge_home", "device", "room", "zone", "light", "grouped_light", "entertainment",
         "entertainment_configuration", "scene", "smart_scene", "zigbee_connectivity"}

# A light: name, archetype, kind, on, brightness, colour (mirek, or x and y). Kinds: gradient, color, ambiance, white, plug.
HOMES = {
    "a": {
        "rooms": [
            ("Living room", "living_room", [
                ("TV strip", "hue_lightstrip_tv", "gradient", True, 60, (0.45, 0.41)),
                ("Left bar", "hue_play", "color", True, 50, (0.3, 0.2)),
                ("Right bar", "hue_play", "color", True, 50, (0.2, 0.3)),
                ("Floor lamp", "floor_shade", "color", True, 70, 400),
                ("Shelf lamp", "table_shade", "color", True, 40, 366),
                ("Radio plug", "plug", "plug", True, None, None)]),
            ("Kitchen", "kitchen", [
                ("Kitchen ceiling", "ceiling_round", "ambiance", True, 80, 300),
                ("Kitchen counter", "classic_bulb", "white", True, 80, None)]),
            ("Hallway", "hallway", [("Hallway ceiling", "ceiling_round", "ambiance", False, 100, 366)])],
        "switch": ("Hallway switch", "Hallway"),  # a device in a room that is not a light
        "lost": "Shelf lamp",                     # no radio contact
        "zone": ("Downstairs", "downstairs", ["Floor lamp", "Kitchen ceiling", "Hallway ceiling"]),
        "area": ("TV area", "screen", ["TV strip", "Left bar", "Right bar", "Floor lamp"]),
        "scenes": [("Living room", "Evening", 30, 447), ("Kitchen", "Cooking", 100, 233)]},
    "b": {
        "rooms": [
            ("Bedroom", "bedroom", [
                ("Bed left", "table_shade", "color", True, 20, 447),
                ("Bed right", "table_shade", "color", True, 20, 447),
                ("Bed ceiling", "ceiling_round", "ambiance", True, 80, 366)]),
            ("Attic", "attic", [("Attic lamp", "sultan_bulb", "color", True, 60, (0.16, 0.06))]),
            ("Office", "office", [("Desk lamp", "table_shade", "ambiance", False, 100, 233)])],
        "area": ("Bedroom area", "music", ["Bed left", "Bed right"]),
        "scenes": [("Bedroom", "Night", 5, 454)]},
    "c": {  # nobody has put its lamps into rooms
        "rooms": [],
        "loose": [
            ("Landing", "ceiling_round", "color", True, 60, 366),
            ("Gallery", "table_shade", "white", False, 100, None),
            ("Fan plug", "plug", "plug", False, None, None)],
        "area": ("Landing area", "music", ["Landing", "Landing"]),
        "scenes": []},
}


def say(who, do, **more):
    with SAY:
        print(json.dumps({"t": round(time.monotonic() - START, 2), "who": who, "do": do, **more}), flush=True)


def step(percent):
    """Brightness as the bridge keeps it: 253 steps up to 100 %, never 0 (80 is read back as 79.84)."""
    return round(max(1, round(percent * 2.53)) / 2.53, 2)


def white_xy(mirek):
    """The point of a white tone in the colour space (cubic approximation of the Planckian locus)."""
    t = 1e6 / mirek
    if t <= 4000: x = -0.2661239e9 / t**3 - 0.2343589e6 / t**2 + 0.8776956e3 / t + 0.179910
    else: x = -3.0258469e9 / t**3 + 2.1070379e6 / t**2 + 0.2226347e3 / t + 0.240390
    if t <= 2222: y = -1.1063814 * x**3 - 1.34811020 * x**2 + 2.18555832 * x - 0.20219683
    elif t <= 4000: y = -0.9549476 * x**3 - 1.37418593 * x**2 + 2.09137015 * x - 0.16748867
    else: y = 3.0817580 * x**3 - 5.87338670 * x**2 + 3.75112997 * x - 0.37001483
    return {"x": round(x, 4), "y": round(y, 4)}


def number(value, low, high):
    """True if the value is in range; ValueError if it is not a number at all."""
    if isinstance(value, bool) or not isinstance(value, (int, float)): raise ValueError(f"not a number: {value!r}")
    return low <= value <= high


def read_put(body):
    """A PUT body as {attribute: value} and the paths of values out of range; an exception if the form is wrong."""
    unknown = set(body) - set(PATHS) - {"type", "dynamics"}
    if unknown: raise ValueError(f"not known to the mock: {sorted(unknown)}")
    new, bad = {}, []
    if "on" in body:
        new["on"] = body["on"]["on"]
        if not isinstance(new["on"], bool): raise ValueError("on.on is not true or false")
    if "dimming" in body: new["dimming"] = body["dimming"]["brightness"]
    if "color_temperature" in body: new["color_temperature"] = body["color_temperature"]["mirek"]
    if "color" in body: new["color"] = {"x": body["color"]["xy"]["x"], "y": body["color"]["xy"]["y"]}
    if "gradient" in body:
        points = [p["color"]["xy"] for p in body["gradient"]["points"]]
        if len(points) == 1 or not all(number(p[k], 0, 1) for p in points for k in "xy"): raise ValueError("points of the gradient")
        new["gradient"] = {"points": [{"color": {"xy": {"x": p["x"], "y": p["y"]}}} for p in points], **({"mode": body["gradient"]["mode"]} if "mode" in body["gradient"] else {})}
    if "dimming" in new and not number(new["dimming"], 0, 100): bad.append("dimming")
    if "color_temperature" in new and not number(new["color_temperature"], 153, 500): bad.append("color_temperature")
    if "color" in new and not all([number(v, 0, 1) for v in new["color"].values()]): bad.append("color")
    paths = [PATHS[a] for a in bad]
    if not number(body.get("dynamics", {}).get("duration", 0), 0, 6_000_000): paths.append(".dynamics.duration")
    return {a: v for a, v in new.items() if a not in bad}, paths


def set_light(light, new):
    """Take the values the light has the abilities for."""
    if "on" in new: light["on"]["on"] = new["on"]
    if "dimming" in new and "dimming" in light: light["dimming"]["brightness"] = step(new["dimming"])
    if "color_temperature" in new and "color_temperature" in light:
        ct = light["color_temperature"]
        ct["mirek"] = min(max(round(new["color_temperature"]), ct["mirek_schema"]["mirek_minimum"]), ct["mirek_schema"]["mirek_maximum"])
        ct["mirek_valid"] = True
        if "color" in light: light["color"]["xy"] = white_xy(ct["mirek"])
    if "color" in new and "color" in light:
        light["color"]["xy"] = dict(new["color"])
        light["color_temperature"].update(mirek=None, mirek_valid=False)
    if "gradient" in light and ("color" in new or "color_temperature" in new): light["gradient"]["points"] = []
    if "gradient" in new and "gradient" in light:  # assumed: the colour then is that of the first point
        light["gradient"].update(new["gradient"])
        light["color"]["xy"] = dict(new["gradient"]["points"][0]["color"]["xy"])
        light["color_temperature"].update(mirek=None, mirek_valid=False)


def row(light):
    ct, color = light.get("color_temperature", {}), light.get("color", {})
    return {"id": light["id"], "name": light["metadata"]["name"], "on": light["on"]["on"],
            "brightness": light.get("dimming", {}).get("brightness"), "mirek": ct.get("mirek"), "xy": color.get("xy"), "mode": light["mode"],
            "gradient": [p["color"]["xy"] for p in light.get("gradient", {}).get("points", [])]}


class Home:
    """All resources of one bridge. Every method that touches them is called with the lock held."""

    def __init__(self, args):
        self.lock, self.all, self.args = threading.RLock(), {}, args
        self.members = {}   # grouped_light id -> its lights
        self.keys = {}      # application key -> name of the app
        self.puts = {kind: collections.deque() for kind in LIMITS}
        self.asked = None   # time of the first pairing request
        self.run = 0        # counts starts and stops of streaming
        self.count = 0
        self.build(HOMES[args.rooms])

    # --- the made-up home ---

    def add(self, kind, name, /, **fields):
        """The id depends on bridge, home, type and name only, so it is the same at every start."""
        rid = str(uuid.uuid5(uuid.NAMESPACE_URL, f"mock-bridge/{self.args.id}/{self.args.rooms}/{kind}/{name}"))
        self.all[rid] = {"id": rid, "type": kind, **fields}
        return self.all[rid]

    @staticmethod
    def ref(resource): return {"rid": resource["id"], "rtype": resource["type"]}

    def device(self, name, archetype, model, **services):
        """A device with its services; each keyword is a service type with the fields of that service."""
        self.count += 1
        device = self.add("device", name, id_v1=f"/lights/{self.count}", identify={}, metadata={"name": name, "archetype": archetype}, services=[],
                          product_data={"model_id": model, "manufacturer_name": "Mock", "product_name": f"Mock {model}",
                                        "product_archetype": archetype, "certified": False, "software_version": "1.0.0"})
        radio = {"status": "connected", "mac_address": f"00:17:88:01:00:00:00:{self.count:02x}"}
        for kind, fields in {**services, "zigbee_connectivity": radio}.items():
            device["services"].append(self.ref(self.add(kind, name, owner=self.ref(device), **fields)))
        return device

    def light(self, name, archetype, kind, on, percent, colour):
        light = {"id_v1": f"/lights/{self.count + 1}", "service_id": 0, "identify": {}, "metadata": {"name": name, "archetype": archetype, "function": "mixed"},
                 "on": {"on": on}, "mode": "normal", "alert": {"action_values": ["breathe"]}, "signaling": {"signal_values": ["no_signal", "on_off"]},
                 "dynamics": {"status": "none", "status_values": ["none"], "speed": 0.0, "speed_valid": False}}
        if kind != "plug": light |= {"dimming": {"brightness": 100.0, "min_dim_level": 0.2}, "dimming_delta": {}}
        if kind in ("gradient", "color", "ambiance"):
            schema = {"mirek_minimum": 153, "mirek_maximum": 454 if kind == "ambiance" else 500}
            light |= {"color_temperature": {"mirek": WARM, "mirek_valid": True, "mirek_schema": schema}, "color_temperature_delta": {}}
        services = {"light": light}
        if kind in ("gradient", "color"):
            light["color"] = {"xy": white_xy(WARM), "gamut": GAMUT, "gamut_type": "C"}
            parts = 3 if kind == "gradient" else 1
            services["entertainment"] = {"renderer": True, "proxy": True, "equalizer": True, "segments": {
                "configurable": False, "max_segments": parts, "segments": [{"start": i, "length": 1} for i in range(parts)]}}
        new = {} if percent is None else {"dimming": percent}
        if colour: new["color" if isinstance(colour, tuple) else "color_temperature"] = dict(zip("xy", colour)) if isinstance(colour, tuple) else colour
        if kind == "gradient":
            light["gradient"] = {"points": [], "mode": "interpolated_palette", "points_capable": 5, "pixel_count": 24,
                                 "mode_values": ["interpolated_palette", "interpolated_palette_mirrored", "random_pixelated"]}
        set_light(light, new)
        if kind == "gradient": light["gradient"]["points"] = [{"color": {"xy": {"x": x, "y": 0.41}}} for x in (0.45, 0.4, 0.35, 0.3, 0.25)]
        return self.device(name, archetype, f"MOCK-{kind}", **services)

    def group(self, kind, name, number, children, lights, **fields):
        group = self.add(kind, name, id_v1=f"/groups/{number}", children=[self.ref(c) for c in children], **fields)
        joined = {"on": {"on": False}, "alert": {"action_values": ["breathe"]}, "signaling": {"signal_values": ["no_signal", "on_off"]}, "dynamics": {}}
        for ability in ("dimming_delta", "color_temperature", "color_temperature_delta", "color"):
            if any(ability in light for light in lights): joined[ability] = {}
        service = self.add("grouped_light", name, id_v1=f"/groups/{number}", owner=self.ref(group), **joined)
        group["services"] = [self.ref(service)]
        self.members[service["id"]] = lights
        return group

    def build(self, home):
        args = self.args
        bridge = self.device(args.name, "bridge_v2", "BSB002", entertainment={"renderer": False, "proxy": True, "equalizer": False, "max_streams": 1},
                             bridge={"bridge_id": args.id.lower(), "time_zone": {"time_zone": "UTC"}})
        rooms, number = [], 0
        for name, archetype, lights in home["rooms"]:
            number += 1
            devices = [self.light(*light) for light in lights]
            if home.get("switch", ("", ""))[1] == name: devices.append(self.device(home["switch"][0], "unknown_archetype", "MOCK-switch"))
            rooms.append(self.group("room", name, number, devices, [self.named(light[0]) for light in lights], metadata={"name": name, "archetype": archetype}))
        if "zone" in home:
            name, archetype, names = home["zone"]
            lights = [self.named(n) for n in names]
            self.group("zone", name, number + 1, lights, lights, metadata={"name": name, "archetype": archetype})
        loose = [self.light(*light) for light in home.get("loose", [])]
        self.group("bridge_home", "home", 0, rooms + loose + [bridge], self.of("light"))
        if "lost" in home: self.named(home["lost"], "zigbee_connectivity")["status"] = "connectivity_issue"

        name, kind, names = home["area"]
        services, channels = [self.named(n, "entertainment") for n in names], []
        places = [{"x": round(-1 + 2 * i / (len(names) - 1), 2), "y": 1.0, "z": 0.0} for i in range(len(names))]
        for service, place in zip(services, places):
            for part in service["segments"]["segments"]:
                channels.append({"channel_id": len(channels), "position": place, "members": [{"service": self.ref(service), "index": part["start"]}]})
        self.area_lights = [self.named(n) for n in names]
        self.area = self.add("entertainment_configuration", name, id_v1=f"/groups/{number + 2}", name=name, metadata={"name": name},
                             configuration_type=kind, status="inactive", channels=channels, light_services=[self.ref(l) for l in self.area_lights],
                             stream_proxy={"mode": "auto", "node": self.ref(self.named(args.name, "entertainment"))},
                             locations={"service_locations": [{"service": self.ref(s), "position": p, "positions": [p], "equalization_factor": 1.0}
                                                              for s, p in zip(services, places)]})
        for number, (room, name, percent, mirek) in enumerate(home["scenes"], 1):
            group, actions = self.named(room, "room"), []
            for light in self.members[group["services"][0]["rid"]]:
                action = {"on": {"on": True}}
                if "dimming" in light: action["dimming"] = {"brightness": step(percent)}
                if "color_temperature" in light: action["color_temperature"] = {"mirek": mirek}
                actions.append({"target": self.ref(light), "action": action})
            self.add("scene", name, id_v1=f"/scenes/mock{number}", metadata={"name": name}, group=self.ref(group), actions=actions, speed=0.5,
                     palette={"color": [], "dimming": [], "color_temperature": [], "effects": []}, auto_dynamic=False, status={"active": "inactive"})

        if not home["rooms"]: return
        first = home["rooms"][0][0]
        self.add("smart_scene", "Natural light", id_v1="/scenes/smart1", metadata={"name": "Natural light"}, group=self.ref(self.named(first, "room")),
                 week_timeslots=[], transition_duration=60000, state="inactive")

    # --- reading ---

    def of(self, kind): return [r for r in self.all.values() if r["type"] == kind]

    def named(self, name, kind="light"):
        """The resource of this type with this name; services are found by the name of their device."""
        for r in self.of(kind):
            if (r.get("metadata") or self.all[r["owner"]["rid"]]["metadata"])["name"] == name: return r

    def get(self, kind=None, rid=None):
        for r in self.of("grouped_light"):  # joined values: any light on; mean brightness of the lights that are on
            lights = [l for l in self.members[r["id"]] if l["on"]["on"]]
            r["on"]["on"] = bool(lights)
            if "dimming_delta" in r:
                levels = [l["dimming"]["brightness"] for l in lights if "dimming" in l]
                r["dimming"] = {"brightness": round(sum(levels) / len(levels), 2) if levels else 0.0}
        return [r for r in self.all.values() if kind in (None, r["type"]) and rid in (None, r["id"])]

    def state(self): return [row(light) for light in self.of("light")]

    # --- changing ---

    def too_fast(self, kind):
        """Counts the PUTs of the last second that were let through."""
        now, times = time.monotonic(), self.puts[kind]
        while times and now - times[0] >= 1: times.popleft()
        if len(times) >= LIMITS[kind]: return True
        times.append(now)
        return False

    def lost(self, light): return self.named(light["metadata"]["name"], "zigbee_connectivity")["status"] != "connected"

    def put(self, resource, body):
        """PUT to a light or a grouped_light. Returns the error entries and whether streaming kept a light from changing."""
        new, bad = read_put(body)
        rid, group = resource["id"], resource["type"] == "grouped_light"
        lights = self.members[rid] if group else [resource]
        free = [l for l in lights if l["mode"] == "normal"]  # streaming lights take nothing, and nothing says so
        dark = any(not l["on"]["on"] for l in free)
        # A group command without "on" passes its dark members by; a single light keeps the value for the next "on".
        takers = [l for l in free if l["on"]["on"]] if group and "on" not in new else free
        errors = [("client_error", f"invalid attribute value ({path}) for resource {rid}") for path in bad]
        for attribute in new:
            device, path = f"device ({resource['type']}) {rid}", ".on" if group and attribute == "on" else PATHS[attribute]
            if not any(attribute in l for l in lights):
                errors.append(("client_error", f"attribute ({path}) is not supported by resource {rid}"))
            elif any(self.lost(l) for l in takers):
                errors.append(("communication_error", f"{device} has communication issues, command ({path}) may not have effect"))
            elif (dark and new.get("on") is not True and (group or attribute != "on")) or (free and new.get("on") is False and attribute != "on"):
                errors.append(("attribute_may_have_no_effect", f'{device} is "soft off", command ({path}) may not have effect'))
        olds = [l.get("dimming", {}).get("brightness") for l in takers]
        for light in takers: set_light(light, new)
        seconds = min(body.get("dynamics", {}).get("duration", 0) / 1000, 10)
        if seconds and "dimming" in new and not bad:
            for light, old in zip(takers, olds):
                threading.Thread(target=self.fade, args=(light, old, light["dimming"]["brightness"], seconds), daemon=True).start()
        return [{"description": text, "error_code": code} for code, text in errors], len(free) < len(lights)

    def recall(self, scene, body):
        """Carries out a scene. Lamps that are led by the Sync Box take nothing."""
        action = body["recall"]["action"]
        if scene["type"] == "smart_scene":
            if action not in ("activate", "deactivate"): raise ValueError("action")
            scene["state"] = "active" if action == "activate" else "inactive"
            if action == "activate":
                room = self.all[scene["group"]["rid"]]
                for light in self.members[room["services"][0]["rid"]]:
                    if light["mode"] == "normal": set_light(light, {"on": True, "dimming": 77, "color_temperature": 250})
            return
        if action not in ("active", "static", "dynamic_palette"): raise ValueError("action")
        for a in scene["actions"]:
            light = self.all[a["target"]["rid"]]
            if light["mode"] == "normal": set_light(light, read_put(a["action"])[0])

    def fade(self, light, old, goal, seconds):
        begin, last = time.monotonic(), goal
        while True:
            part = min((time.monotonic() - begin) / seconds, 1)
            with self.lock:
                if light["dimming"]["brightness"] != last: return  # somebody else has set it
                last = light["dimming"]["brightness"] = round(old + (goal - old) * part, 2) if part < 1 else goal
            if part == 1: return
            time.sleep(0.05)

    def stream(self, active, streamer):
        """Start or stop streaming to the area. False if nothing changed."""
        if (self.area["status"] == "active") == active: return False
        self.run += 1
        self.area["status"] = "active" if active else "inactive"
        for light in self.area_lights: light["mode"] = "streaming" if active else "normal"
        if active:
            self.area["active_streamer"] = {"rid": str(uuid.uuid5(uuid.NAMESPACE_URL, streamer)), "rtype": "auth_v1"}
        else:
            del self.area["active_streamer"]
            timer = threading.Timer(AFTER_STREAM, self.after_stream, [self.run])
            timer.daemon = True
            timer.start()
        return True

    def after_stream(self, run):
        with self.lock:
            if run != self.run: return  # streaming again
            before = self.state()
            if self.args.keep: return
            for light in self.area_lights: set_light(light, {"on": True, "dimming": 100, "color_temperature": WARM})
            say("bridge", "after_stream", brightness=100, mirek=WARM, changed=self.changed(before))

    def changed(self, before): return [new["name"] for old, new in zip(before, self.state()) if old != new]

    def pressed(self):
        """Is the link button pressed at this moment?"""
        now = time.monotonic()
        if self.asked is None or now >= self.asked + self.args.button + 30: self.asked = now
        return now >= self.asked + self.args.button


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version, timeout, wbufsize, disable_nagle_algorithm = "HTTP/1.1", 60, 65536, True
    home = None

    def log_message(self, *_): pass

    def answer(self, code, body):
        data = (body if isinstance(body, str) else json.dumps(body)).encode()
        self.send_response(code)
        self.send_header("Content-Type", "text/html" if isinstance(body, str) else "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def clip(self, code, data=(), errors=()): self.answer(code, {"errors": list(errors), "data": list(data)})
    def refuse(self, code, text): self.clip(code, errors=[{"description": text}])

    def body(self):
        """The JSON object of a request, or None. Always reads the body, so that the connection can be used again."""
        if "Content-Length" not in self.headers: self.close_connection = True
        try: body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        except ValueError: return None
        return body if isinstance(body, dict) else None

    def allowed(self):
        if self.headers.get("hue-application-key") in self.home.keys: return True
        self.answer(403, "<!DOCTYPE html><html><head><title>403 Forbidden</title></head><body><h1>403 Forbidden</h1></body></html>")
        return False

    def target(self):
        """Type and id from /clip/v2/resource[/TYPE[/ID]], or None for any other path."""
        found = re.fullmatch(r"/clip/v2/resource(?:/([a-z_0-9]+)(?:/([0-9a-f-]+))?)?/?", self.path.split("?")[0])
        return found and found.groups()

    def look(self):
        """Writes down who shows a key that is not from here: the token of a box, or the key of another Bridge."""
        key = self.headers.get("hue-application-key")
        if self.headers.get("Authorization") or key and key not in self.home.keys: say("app", "stranger", path=self.path)

    def do_GET(self):
        self.look()
        home = self.home
        if self.path in ("/api/config", "/api/0/config"):
            rid = home.args.id
            return self.answer(200, {"name": home.args.name, "datastoreversion": "190", "swversion": "1978000000", "apiversion": "1.78.0",
                                     "mac": ":".join(re.findall("..", rid[:6] + rid[10:])).lower(), "bridgeid": rid, "factorynew": False,
                                     "replacesbridgeid": None, "modelid": "BSB002", "starterkitid": ""})
        if self.path == "/_test/state":
            with home.lock: return self.answer(200, home.state())
        target = self.target()
        if not target: return self.answer(404, "<!DOCTYPE html><html><body><h1>404 Not Found</h1></body></html>")
        if not self.allowed(): return
        kind, rid = target
        with home.lock:
            data = home.get(kind, rid)
            if kind and kind not in TYPES or rid and not data: return self.refuse(404, "Not Found")
            self.clip(200, data)

    def do_POST(self):
        self.look()
        home, body = self.home, self.body()
        if self.path in ("/api", "/api/"): return self.pair(body)
        if self.path == "/_test/forget":
            with home.lock: home.asked = home.keys.clear() # and its button has to be pressed anew
            return self.answer(200, {"ok": True})
        if self.path == "/_test/room":
            with home.lock:
                lights = home.of("light")
                home.group("room", "New room", 90, [home.all[l["owner"]["rid"]] for l in lights], lights, metadata={"name": "New room", "archetype": "hallway"})
            return self.answer(200, {"ok": True})
        if self.path not in ("/_test/stream", "/_test/light"): return self.refuse(404, "Not Found")
        with home.lock:
            before = home.state()
            try:
                if self.path == "/_test/stream":
                    if not isinstance(body["active"], bool): raise ValueError
                    home.stream(body["active"], "sync box")
                    say("box", "stream", active=body["active"], name=home.area["metadata"]["name"], changed=home.changed(before))
                else:
                    light = next(l for l in home.of("light") if body.get("id") == l["id"] or body.get("name") == l["metadata"]["name"])
                    new, bad = read_put({k: {k2: body[k3]} for k, k2, k3 in (("on", "on", "on"), ("dimming", "brightness", "brightness")) if k3 in body})
                    if bad: raise ValueError
                    set_light(light, new)
                    say("switch", "light", name=light["metadata"]["name"], id=light["id"], body=body, changed=home.changed(before))
            except StopIteration: return self.answer(404, {"error": "no such light"})
            except (AttributeError, KeyError, TypeError, ValueError): return self.answer(400, {"error": "wrong body"})
        self.answer(200, {"ok": True})

    def pair(self, body):
        def error(number, text): return self.answer(200, [{"error": {"type": number, "address": "", "description": text}}])
        if body is None: return error(2, "body contains invalid json")
        app = body.get("devicetype")
        if not isinstance(app, str) or not app: return error(5, "invalid/missing parameters in body")
        with self.home.lock:
            pressed = self.home.pressed()
            key = {"username": secrets.token_urlsafe(30)}
            if pressed: self.home.keys[key["username"]] = app
            say("app", "pair", app=app, ok=pressed)
        if not pressed: return error(101, "link button not pressed")
        if body.get("generateclientkey") is True: key["clientkey"] = secrets.token_hex(16).upper()
        self.answer(200, [{"success": key}])

    def do_PUT(self):
        self.look()
        home, body, target = self.home, self.body(), self.target()
        kind, rid = target or (None, None)

        def refuse(code, text):
            say("app", kind or "put", id=rid, body=body, code=code, changed=[])
            self.refuse(code, text)

        if not self.allowed(): return say("app", kind or "put", id=rid, body=body, code=403, changed=[])
        if kind not in (*LIMITS, "entertainment_configuration") or not rid: return refuse(404, "Not Found")
        with home.lock:
            if kind in LIMITS and home.too_fast(kind): return refuse(429, "too many requests")
            resource, before = home.all.get(rid), home.state()
            if not resource or resource["type"] != kind: return refuse(404, "Not Found")
            if body is None: return refuse(400, "body is not a JSON object")
            errors, more = [], {}
            try:
                if kind in ("scene", "smart_scene"): home.recall(resource, body)
                elif kind in LIMITS: errors, more["streaming"] = home.put(resource, body)
                elif body.get("action") in ("start", "stop"): home.stream(body["action"] == "start", self.headers["hue-application-key"])
                else: return refuse(400, "action is not start or stop")
            except (AttributeError, KeyError, TypeError, ValueError) as e: return refuse(400, f"wrong body: {e}")
            code, name = 207 if errors else 200, (resource.get("metadata") or home.all[resource["owner"]["rid"]].get("metadata", {"name": "home"}))["name"]
            say("app", kind, name=name, id=rid, body=body, code=code, changed=home.changed(before), **more)
        self.clip(code, [home.ref(resource)], errors)


class Server(http.server.ThreadingHTTPServer):
    daemon_threads, request_queue_size = True, 64

    def handle_error(self, request, address):
        if not isinstance(sys.exception(), OSError): super().handle_error(request, address)  # a client that hangs up is no error


def certificate(name):
    """A server context with a fresh self-signed certificate; the files are gone afterwards."""
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.set_alpn_protocols(["http/1.1"])
    with tempfile.TemporaryDirectory() as folder:
        cert, key = os.path.join(folder, "cert.pem"), os.path.join(folder, "key.pem")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "3650",
                        "-subj", f"/O=Mock/CN={name}", "-keyout", key, "-out", cert], check=True, capture_output=True)
        context.load_cert_chain(cert, key)
    return context


def main():
    parser = argparse.ArgumentParser(description="A made-up Hue Bridge on 127.0.0.1")
    parser.add_argument("port", type=int)
    parser.add_argument("--name", default="Bridge A")
    parser.add_argument("--id", default="001788FFFE000001", type=str.upper)
    parser.add_argument("--button", default=2.0, type=float, metavar="SECONDS")
    parser.add_argument("--rooms", default="a", choices=sorted(HOMES))
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--area", metavar="NAME", help="name of the entertainment area")
    args = parser.parse_args()
    if args.area: HOMES[args.rooms]["area"] = (args.area, *HOMES[args.rooms]["area"][1:])
    if not re.fullmatch("[0-9A-F]{16}", args.id): parser.error("--id needs 16 hex digits")
    Handler.home = Home(args)
    context = certificate(args.id.lower())
    server = Server(("127.0.0.1", args.port), Handler)
    # The handshake runs in the thread of the connection, so a client that stalls holds up nobody else.
    server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    print("ready", flush=True)
    try: server.serve_forever()
    except KeyboardInterrupt: pass
    finally: server.server_close()


if __name__ == "__main__":
    main()

//! The Hue Bridge: rooms and lamps, and what happens to them while the Sync Box leads. Only in the home network (CLIP API v2).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::colour;
use crate::config;
use crate::net::{self, Error, Https, services};
use crate::rest;
use crate::theme::Rgb;

#[path = "wiz.rs"]
pub mod wiz;

/// A paired Bridge, as it is kept in the config folder.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub host: String,
    pub key: String,
    pub cert_sha256: Option<String>,
}

/// What a Bridge tells everybody.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct About {
    pub name: String,
    #[serde(rename = "bridgeid")]
    pub id: String,
}

pub struct Client {
    https: Https,
    key: Option<String>,
}

/// What an answer holds. An empty one with a reason does not mean that there is nothing.
fn rows(mut answer: Value) -> Result<Vec<Value>, Error> {
    let reason = answer["errors"][0]["description"].as_str().map(str::to_owned);
    match (answer["data"].take(), reason) {
        (Value::Array(data), reason) if !data.is_empty() || reason.is_none() => Ok(data),
        (_, reason) => Err(Error::Refused(reason.unwrap_or("no data".into()))),
    }
}

impl Client {
    pub fn new(host: &str, key: Option<String>, cert: Option<String>) -> Self {
        Self { https: Https::new(host, cert), key }
    }

    pub fn certificate(&self) -> Option<String> {
        self.https.certificate()
    }

    /// Readable without pairing.
    pub fn about(&self) -> Result<About, Error> {
        let about: About = serde_json::from_str(&self.https.call("GET", "/api/config", None, None)?).map_err(|e| Error::Refused(e.to_string()))?;
        // The number becomes part of a file name.
        let sound = !about.id.is_empty() && about.id.chars().all(|c| c.is_ascii_alphanumeric());
        if sound { Ok(about) } else { Err(Error::Refused("not a Hue Bridge".into())) }
    }

    /// The key for this app, or `None` until the button on the Bridge has been pressed.
    pub fn register(&self) -> Result<Option<String>, Error> {
        let answer = self.https.call("POST", "/api", None, Some(&json!({"devicetype": format!("8K_control#{}", crate::api::HERE)})))?;
        let answer: Value = serde_json::from_str(&answer).map_err(|e| Error::Refused(e.to_string()))?;
        match (&answer[0]["success"]["username"], answer[0]["error"]["type"].as_u64()) {
            (Value::String(key), _) => Ok(Some(key.clone())),
            (_, Some(101)) => Ok(None),
            _ => Err(Error::Refused(answer[0]["error"]["description"].as_str().unwrap_or_default().into())),
        }
    }

    fn call(&self, method: &str, what: &str, body: Option<&Value>) -> Result<String, Error> {
        self.https.call(method, &format!("/clip/v2/resource{what}"), self.key.as_deref().map(|k| ("hue-application-key", k)), body)
    }

    fn get(&self, what: &str) -> Result<Vec<Value>, Error> {
        rows(serde_json::from_str(&self.call("GET", what, None)?).map_err(|e| Error::Refused(e.to_string()))?)
    }

    /// Repeats when the Bridge is asked too fast.
    fn put(&self, what: &str, body: &Value) -> Result<(), Error> {
        for _ in 0..8 {
            match self.call("PUT", what, Some(body)) {
                Err(Error::Busy) => std::thread::sleep(Duration::from_millis(350)),
                other => return other.map(drop),
            }
        }
        Err(Error::Busy)
    }

    fn lights(&self) -> Result<Lights, Error> {
        Ok(self.get("/light")?.iter().filter_map(Light::read).map(|l| (l.id.clone(), l)).collect())
    }
}

pub type Lights = BTreeMap<String, Light>;

/// What a lamp shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub id: String,
    pub on: bool,
    /// Percent. Missing for lamps and plugs that only know on and off.
    pub brightness: Option<f64>,
    pub mirek: Option<f64>,
    pub xy: Option<[f64; 2]>,
    /// The points of a light strip with several colours, as the Bridge wrote them.
    pub gradient: Option<Value>,
    /// The Sync Box leads it at the moment; the other values are then those from before.
    #[serde(skip)]
    pub streaming: bool,
    #[serde(skip)]
    pub name: String,
    /// It knows colours, and white tones from this mirek to that one.
    #[serde(default)]
    pub colours: bool,
    #[serde(default)]
    pub whites: Option<(u32, u32)>,
    /// What a WiZ lamp has said of its scene, colour and brightness, to say the same to it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pilot: Option<Value>,
    /// A WiZ lamp that does not answer: perhaps somebody has taken its power away.
    #[serde(skip)]
    pub silent: bool,
}

/// A colour or a white tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Hue, and how full the colour is, from 0 to 1.
    Colour(f32, f32),
    /// Mirek.
    White(u32),
}

/// What somebody wants of a lamp or a room. Only what is given changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub on: Option<bool>,
    /// Percent.
    pub brightness: Option<u32>,
    pub tone: Option<Tone>,
}

impl Want {
    pub fn on(on: bool) -> Self {
        Self { on: Some(on), ..Default::default() }
    }

    pub fn brightness(percent: u32) -> Self {
        Self { brightness: Some(percent), ..Default::default() }
    }

    pub fn tone(tone: Tone) -> Self {
        Self { tone: Some(tone), ..Default::default() }
    }

    fn write(&self) -> Value {
        let mut body = json!({});
        if let Some(on) = self.on {
            body["on"] = json!({"on": on}); // only when asked for: it lights every lamp of the room
        }
        if let Some(b) = self.brightness {
            body["dimming"] = json!({"brightness": b.max(1)});
        }
        match self.tone {
            Some(Tone::White(mirek)) => body["color_temperature"] = json!({"mirek": mirek.clamp(153, 500)}),
            Some(Tone::Colour(hue, full)) => {
                let [x, y] = colour::to_xy(hue, full).map(|v| (v * 1e4).round() / 1e4);
                body["color"] = json!({"xy": {"x": x, "y": y}});
            }
            None => {}
        }
        body
    }

    /// Whether the other one asks for at least the same things.
    fn within(&self, other: &Want) -> bool {
        (self.on.is_none() || other.on.is_some()) && (self.brightness.is_none() || other.brightness.is_some()) && (self.tone.is_none() || other.tone.is_some())
    }
}

impl Light {
    fn read(v: &Value) -> Option<Self> {
        let xy = |v: &Value| Some([v["x"].as_f64()?, v["y"].as_f64()?]);
        let points = v["gradient"]["points"].as_array().filter(|p| p.len() > 1);
        Some(Self {
            id: v["id"].as_str()?.into(),
            on: v["on"]["on"].as_bool()?,
            brightness: v["dimming"]["brightness"].as_f64(),
            mirek: v["color_temperature"]["mirek"].as_f64().filter(|_| v["color_temperature"]["mirek_valid"] != false),
            // A scene may name only the colours of a strip; the first one stands for it where one colour is wanted.
            xy: xy(&v["color"]["xy"]).or_else(|| xy(&points?[0]["color"]["xy"])),
            gradient: points.map(|p| match v["gradient"]["mode"].as_str() {
                Some(mode) => json!({"points": p, "mode": mode}),
                None => json!({"points": p}),
            }),
            streaming: v["mode"] == "streaming",
            name: v["metadata"]["name"].as_str().unwrap_or_default().into(),
            colours: v["color"].is_object(),
            whites: v["color_temperature"].is_object().then(|| {
                let end = |name: &str, or: u64| v["color_temperature"]["mirek_schema"][name].as_u64().unwrap_or(or).clamp(153, 500) as u32;
                (end("mirek_minimum", 153), end("mirek_maximum", 500))
            }),
            ..Default::default()
        })
    }

    /// What only knows on and off is a plug or a switch. Such a thing is switched only by itself, never together with others.
    pub fn is_lamp(&self) -> bool {
        self.brightness.is_some()
    }

    /// The request that brings the lamp back to this.
    fn write(&self, gradient: bool) -> Value {
        let mut body = json!({"on": {"on": self.on}});
        if !self.on {
            return body; // a brightness would be refused, and a duration spoils the next switching on
        }
        if let Some(b) = self.brightness {
            body["dimming"] = json!({"brightness": b});
        }
        if let Some(g) = self.gradient.as_ref().filter(|_| gradient) {
            body["gradient"] = g.clone();
        } else if let Some(m) = self.mirek {
            body["color_temperature"] = json!({"mirek": m.round() as u64});
        } else if let Some([x, y]) = self.xy {
            body["color"] = json!({"xy": {"x": x, "y": y}});
        }
        body
    }

    fn ask(&mut self, want: &Want) {
        self.on = want.on.unwrap_or(self.on);
        if !self.on {
            return;
        }
        self.brightness = self.brightness.map(|b| want.brightness.map_or(b, f64::from));
        match (want.tone, self.whites) {
            (Some(Tone::Colour(hue, full)), _) if self.colours => (self.mirek, self.xy, self.gradient) = (None, Some(colour::to_xy(hue, full)), None),
            (Some(Tone::White(mirek)), Some((cold, warm))) => (self.mirek, self.gradient) = (Some(f64::from(mirek.clamp(cold, warm.max(cold)))), None),
            _ => {}
        }
    }

    /// Takes over what the lamp shows in a scene.
    fn become_like(&mut self, scene: &Light) {
        self.on = scene.on;
        if self.on {
            self.brightness = self.brightness.map(|b| scene.brightness.unwrap_or(b));
            if scene.mirek.is_some() || scene.xy.is_some() || scene.gradient.is_some() {
                (self.mirek, self.xy, self.gradient) = (scene.mirek, scene.xy.or(self.xy), scene.gradient.clone());
            }
            self.pilot = scene.pilot.clone().or(self.pilot.take());
        }
    }

    /// The colours along a strip.
    fn strip(&self) -> Option<Vec<[f64; 2]>> {
        let points = self.gradient.as_ref()?["points"].as_array()?;
        points.iter().map(|p| Some([p["color"]["xy"]["x"].as_f64()?, p["color"]["xy"]["y"].as_f64()?])).collect()
    }

    /// Whether the lamp shows what the scene wants of it.
    fn is_like(&self, scene: &Light) -> bool {
        let near = |a: Option<f64>, b: Option<f64>, limit: f64| b.is_none_or(|b| a.is_some_and(|a| (a - b).abs() <= limit));
        let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= 0.02 && (a[1] - b[1]).abs() <= 0.02;
        let colour = match (scene.strip(), scene.xy) {
            (Some(wanted), _) => self.strip().is_some_and(|now| now.len() == wanted.len() && now.into_iter().zip(wanted).all(|(a, b)| same(a, b))),
            (None, Some(wanted)) if scene.mirek.is_none() => self.xy.is_some_and(|now| same(now, wanted)),
            _ => true,
        };
        self.on == scene.on && (!self.on || near(self.brightness, scene.brightness, 2.0) && near(self.mirek, scene.mirek, 6.0) && colour)
    }

    /// Calm version of the lamp's colour, for the glass.
    pub fn colour(&self) -> Rgb {
        match (self.mirek, self.xy) {
            (None, Some(xy)) => {
                let (hue, full) = colour::from_xy(xy);
                colour::calm(hue, full)
            }
            (mirek, _) => colour::white(mirek.unwrap_or(370.0)),
        }
    }

    pub fn tone(&self) -> Option<Tone> {
        match (self.mirek, self.xy) {
            (Some(m), _) => Some(Tone::White(m.round() as u32)),
            (None, Some(xy)) => {
                let (hue, full) = colour::from_xy(xy);
                Some(Tone::Colour(hue, full))
            }
            _ => None,
        }
    }
}

/// A kept mood of a room. The Bridge carries it out; the app only knows how it looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub id: String,
    pub name: String,
    /// The room or zone it belongs to.
    pub room: String,
    /// It follows the time of the day; then nothing is known about its lamps.
    clock: bool,
    running: bool,
    lights: Vec<Light>,
}

impl Scene {
    fn read(v: &Value) -> Option<Self> {
        let clock = match v["type"].as_str()? {
            "scene" => false,
            "smart_scene" => true,
            _ => return None,
        };
        let light = |a: &Value| {
            let mut light = a["action"].clone();
            light["id"] = a["target"]["rid"].clone();
            if light["on"].is_null() {
                light["on"] = json!({"on": true});
            }
            Light::read(&light)
        };
        Some(Self {
            id: v["id"].as_str()?.into(),
            name: v["metadata"]["name"].as_str()?.into(),
            room: v["group"]["rid"].as_str()?.into(),
            clock,
            running: v["state"] == "active",
            lights: v["actions"].as_array().into_iter().flatten().filter_map(light).collect(),
        })
    }

    fn recall(&self) -> (String, Value) {
        let (kind, action) = if self.clock { ("smart_scene", "activate") } else { ("scene", "active") };
        (format!("/{kind}/{}", self.id), json!({"recall": {"action": action}}))
    }

    /// Whether the lamps show it at the moment.
    pub fn shown(&self, lights: &Lights) -> bool {
        if self.clock {
            return self.running;
        }
        let mut known = self.lights.iter().filter_map(|s| lights.get(&s.id).map(|l| l.is_like(s))).peekable();
        known.peek().is_some() && known.all(|same| same)
    }

    pub fn colour(&self) -> Rgb {
        mean(self.lights.iter().filter(|l| l.on))
    }
}

/// The colour of several lamps together.
fn mean<'a>(lights: impl Iterator<Item = &'a Light>) -> Rgb {
    let colours: Vec<Rgb> = lights.map(|l| l.colour()).collect();
    if colours.is_empty() {
        return Light::default().colour();
    }
    std::array::from_fn(|i| colours.iter().map(|c| c[i]).sum::<f32>() / colours.len() as f32)
}

/// A room or a zone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub id: String,
    /// The address for switching all its lamps together.
    pub group: String,
    pub name: String,
    archetype: String,
    pub zone: bool,
    pub lights: BTreeSet<String>,
}

impl Room {
    pub fn symbol(&self) -> &'static str {
        match self.archetype.as_str() {
            "living_room" | "lounge" | "tv" | "recreation" | "man_cave" | "downstairs" => "sofa",
            "bedroom" | "kids_bedroom" | "guest_room" | "nursery" => "bed",
            "kitchen" | "dining" => "kitchen",
            "hallway" | "front_door" | "closet" | "staircase" | "driveway" | "garage" | "carport" | "storage" => "hall",
            "bathroom" | "toilet" | "laundry_room" | "pool" => "bath",
            "office" | "computer" | "studio" | "reading" | "music" => "office",
            "attic" | "upstairs" | "top_floor" | "home" => "attic",
            _ => "bulb",
        }
    }

    /// What is switched with it: its lamps, and its plugs only when there is nothing else.
    pub fn switched<'a>(&self, lights: &'a Lights) -> Vec<&'a Light> {
        let all: Vec<&Light> = self.lights.iter().filter_map(|l| lights.get(l)).collect();
        if all.iter().any(|l| l.is_lamp()) { all.into_iter().filter(|l| l.is_lamp()).collect() } else { all }
    }

    /// Whether a lamp is on, the brightness in percent and the colour. In the dark it is what comes back when the room is switched on.
    pub fn shows(&self, lights: &Lights, before: &Before) -> (bool, u32, Rgb) {
        let lamps = self.switched(lights);
        let on: Vec<Light> = lamps.iter().filter(|l| l.on).map(|l| (*l).clone()).collect();
        let lit = !on.is_empty();
        let shown = if lit { on } else { before.comes(&lamps) };
        let levels: Vec<f64> = shown.iter().filter_map(|l| l.brightness).collect();
        let brightness = if levels.is_empty() { 100.0 } else { levels.iter().sum::<f64>() / levels.len() as f64 };
        (lit, (brightness.round() as u32).clamp(1, 100), mean(shown.iter()))
    }

    /// The Sync Box leads some of its lamps at the moment.
    pub fn is_led(&self, lights: &Lights) -> bool {
        self.lights.iter().any(|l| lights.get(l).is_some_and(|l| l.streaming))
    }

    /// Whether one of these lamps belongs to it.
    pub fn has(&self, lamps: &Lights) -> bool {
        self.lights.iter().any(|l| lamps.contains_key(l))
    }

    /// Its lamps by their names.
    pub fn lamps<'a>(&self, lights: &'a Lights) -> Vec<&'a Light> {
        by_name(&self.lights, lights)
    }

    /// Whether brightness means anything here: a room with nothing but plugs only knows on and off.
    pub fn dims(&self, lights: &Lights) -> bool {
        self.lights.iter().filter_map(|l| lights.get(l)).any(|l| l.brightness.is_some())
    }
}


fn by_name<'a>(ids: &BTreeSet<String>, lights: &'a Lights) -> Vec<&'a Light> {
    let mut lamps: Vec<&Light> = ids.iter().filter_map(|l| lights.get(l)).collect();
    lamps.sort_by_key(|l| l.name.to_lowercase());
    lamps
}

/// The lamps around the television that the Sync Box leads.
#[derive(Clone, Debug, Default, PartialEq)]
struct Area {
    id: String,
    name: String,
    lights: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub rooms: Vec<Room>,
    pub scenes: Vec<Scene>,
    areas: Vec<Area>,
    /// Lamps that belong to no room.
    loose: BTreeSet<String>,
    /// The address for all lamps of this Bridge together.
    all: Option<String>,
}

impl Home {
    fn read(data: &[Value]) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let of = |kind: &'static str| data.iter().filter(move |v| v["type"] == kind);
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let service = |v: &Value, kind: &str| list(&v["services"]).iter().filter(|s| s["rtype"] == kind).map(|s| text(&s["rid"])).collect::<Vec<_>>();
        let lights_of = |v: &Value| -> BTreeSet<String> {
            list(&v["children"])
                .iter()
                .flat_map(|c| match c["rtype"].as_str() {
                    Some("light") => vec![text(&c["rid"])],
                    Some("device") => of("device").filter(|d| d["id"] == c["rid"]).flat_map(|d| service(d, "light")).collect(),
                    _ => vec![],
                })
                .collect()
        };
        let mut rooms: Vec<Room> = ["room", "zone"]
            .into_iter()
            .flat_map(|kind| of(kind).map(move |v| (kind, v)))
            .filter_map(|(kind, v)| {
                Some(Room {
                    id: text(&v["id"]),
                    group: service(v, "grouped_light").first()?.clone(),
                    name: text(&v["metadata"]["name"]),
                    archetype: text(&v["metadata"]["archetype"]),
                    zone: kind == "zone",
                    lights: lights_of(v),
                })
            })
            .filter(|r| !r.lights.is_empty())
            .collect();
        rooms.sort_by_key(|r| (r.zone, r.name.to_lowercase()));
        let in_a_room = |id: &String| rooms.iter().any(|r| !r.zone && r.lights.contains(id));
        let loose = of("light").map(|l| text(&l["id"])).filter(|id| !in_a_room(id)).collect();
        let area_lights = |v: &Value| -> BTreeSet<String> {
            let named: BTreeSet<String> = list(&v["light_services"]).iter().map(|l| text(&l["rid"])).collect();
            if !named.is_empty() {
                return named;
            }
            // Newer Bridges leave that list empty; the way then goes over the entertainment service of the device.
            let members: Vec<Value> = list(&v["channels"]).iter().flat_map(|c| list(&c["members"])).map(|m| m["service"]["rid"].clone()).collect();
            of("entertainment").filter(|e| members.contains(&e["id"])).filter(|e| e["renderer_reference"]["rtype"] == "light").map(|e| text(&e["renderer_reference"]["rid"])).collect()
        };
        let mut scenes: Vec<Scene> = data.iter().filter_map(Scene::read).collect();
        scenes.sort_by_key(|s| s.name.to_lowercase());
        Self {
            rooms,
            scenes,
            loose,
            areas: of("entertainment_configuration").map(|v| Area { id: text(&v["id"]), name: text(&v["metadata"]["name"]), lights: area_lights(v) }).collect(),
            all: of("bridge_home").flat_map(|v| service(v, "grouped_light")).next(),
        }
    }

    fn lights_of(&self, target: &Target) -> BTreeSet<String> {
        match target {
            Target::Room(group) => self.rooms.iter().find(|r| r.group == *group).map(|r| r.lights.clone()).unwrap_or_default(),
            Target::Lamp(id) => [id.clone()].into(),
        }
    }

    /// The lamps of the area that the Sync Box uses. It is only on one Bridge, so there may be none.
    fn area(&self, area: &AreaName) -> BTreeSet<String> {
        let by_id = self.areas.iter().find(|a| a.id.eq_ignore_ascii_case(&area.id));
        by_id.or_else(|| self.areas.iter().find(|a| !area.name.is_empty() && a.name == area.name)).map(|a| a.lights.clone()).unwrap_or_default()
    }

    /// The lamps that belong to no room, by their names.
    pub fn without_room<'a>(&self, lights: &'a Lights) -> Vec<&'a Light> {
        by_name(&self.loose, lights)
    }

    /// The rooms whose other lamps are dimmed: the chosen ones, or those where the area is.
    pub fn dimmed_rooms(&self, area: &AreaName, chosen: Option<&Vec<String>>) -> Vec<String> {
        let lights = self.area(area);
        let takes_part = |r: &&Room| match chosen {
            Some(ids) => ids.contains(&r.id),
            None => !r.zone && !r.lights.is_disjoint(&lights),
        };
        self.rooms.iter().filter(takes_part).map(|r| r.id.clone()).collect()
    }
}

/// How the Sync Box names the area it uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaName {
    /// The number of its Bridge; empty when the box does not tell.
    pub bridge: String,
    pub id: String,
    pub name: String,
}

impl AreaName {
    /// The area as seen from this Bridge: another one may have an area with the same name.
    pub fn on(&self, bridge: &str) -> Self {
        if self.bridge.is_empty() || self.bridge.eq_ignore_ascii_case(bridge) { self.clone() } else { Self::default() }
    }
}

/// Which lamps were lit when several went off together, so that on means as before. Kept in a file, too.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    /// Dark lamps that went off with others. First as they were, then as the Bridge reports them in the dark.
    pub dark: Lights,
    /// Dark lamps that a film had changed, as they were before it. All others keep by themselves what they showed last.
    pub changed: Lights,
    /// What was lit when everything went off, and when that was (seconds since 1970).
    pub all: Option<(u64, Lights)>,
    /// This was not the key for all lamps: a film had switched them off, and its end was noticed too late.
    pub film: bool,
}

impl Before {
    /// What comes back when these are switched on: those that went off together, or simply all.
    fn comes(&self, lamps: &[&Light]) -> Vec<Light> {
        let noted = lamps.iter().any(|l| self.dark.contains_key(&l.id));
        lamps.iter().filter(|l| !noted || self.dark.contains_key(&l.id)).map(|l| self.changed.get(&l.id).unwrap_or(l).clone()).collect()
    }

    /// A room that was used since needs no note any more: one of its lamps has been lit, or shows something else in the dark than before.
    /// The same when a noted lamp has never gone off, because the Sync Box leads it. `old`: what was read before.
    fn clear(&mut self, home: &Home, old: &Lights, lights: &Lights) {
        let used = |l: &&Light| match self.dark.get(&l.id) {
            None if l.on => old.get(&l.id).is_none_or(|o| !o.on),
            Some(dark) => l.on || !dark.on && !self.changed.contains_key(&l.id) && !shows_still(l, dark),
            None => false,
        };
        let used: Vec<&String> = lights.values().filter(used).map(|l| &l.id).collect();
        let rooms: Vec<&Room> = home.rooms.iter().filter(|r| !r.zone && r.switched(lights).iter().any(|l| used.contains(&&l.id))).collect();
        self.dark.retain(|id, _| lights.get(id).is_some_and(|l| !l.on) && !rooms.iter().any(|r| r.lights.contains(id)));
        self.changed.retain(|id, _| lights.get(id).is_some_and(|l| !l.on));
        for (id, dark) in self.dark.iter_mut().filter(|(_, dark)| dark.on) {
            dark.clone_from(&lights[id]);
        }
    }

    /// `lamps` were switched off by a film at `since`, and nobody brings them back by himself any more.
    fn offer(&mut self, since: u64, lamps: Lights) {
        if !lamps.is_empty() && self.all.as_ref().is_none_or(|all| all.0 < since) {
            (self.all, self.film) = (Some((since, lamps)), true);
        }
    }
}

/// What the lamps showed before the film. Kept in a file, because the app may be closed in between.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Seconds since 1970.
    since: u64,
    area: Vec<Light>,
    /// Lamps the app has dimmed, and to which brightness (0: switched off).
    others: Vec<(Light, f64)>,
    /// Scenes that follow the clock, chosen during the film, with their lamps. Only the Bridge knows what these show, so it is asked again.
    clocks: Vec<(String, BTreeSet<String>)>,
}

impl Memory {
    fn is_empty(&self) -> bool {
        self.area.is_empty() && self.others.is_empty()
    }

    /// What is asked for in the app counts like the state before the film.
    fn asked(&mut self, lamps: &BTreeSet<String>, change: impl FnMut(&mut Light)) {
        self.clocks.iter_mut().for_each(|c| c.1.retain(|l| !lamps.contains(l)));
        self.clocks.retain(|c| !c.1.is_empty());
        self.area.iter_mut().chain(self.others.iter_mut().map(|o| &mut o.0)).filter(|l| lamps.contains(&l.id)).for_each(change);
    }
}

/// Which lamps are dimmed for the film: those that are on and brighter, never plugs, and none that the Sync Box leads.
fn to_dim<'a>(home: &Home, lights: &'a Lights, area: &BTreeSet<String>, rooms: &[String], level: f64) -> Vec<&'a Light> {
    let chosen: BTreeSet<&String> = home.rooms.iter().filter(|r| rooms.contains(&r.id)).flat_map(|r| &r.lights).collect();
    lights.values().filter(|l| chosen.contains(&l.id) && !area.contains(&l.id)).filter(|l| l.on && !l.streaming && l.brightness.is_some_and(|b| b > level + 1.0)).collect()
}

/// Which of the dimmed lamps come back: only those that still are as the app has left them.
fn to_restore<'a>(others: &'a [(Light, f64)], now: &Lights) -> Vec<&'a Light> {
    let untouched = |l: &Light, level: f64| if level > 0.0 { l.on && l.brightness.is_some_and(|b| (b - level).abs() < 1.5) } else { !l.on };
    others.iter().filter(|(before, level)| now.get(&before.id).is_some_and(|l| untouched(l, *level))).map(|(before, _)| before).collect()
}

/// What happens to the lamps around the television after a film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Around {
    /// They stay as they are: too much time has passed.
    Leave,
    /// They come back, except those that somebody has switched in the meantime.
    Lit,
    All,
}

/// What is switched: a room or zone by its `group`, or a single lamp.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Room(String),
    Lamp(String),
}

/// What somebody looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Eyes {
    /// A page with lamps.
    Lights,
    /// Only the background, which follows the lamps.
    Theme,
    #[default]
    Away,
}

pub enum Cmd {
    /// Brightness and colour of a room reach only its lit lamps. `moving` while the hand is still on it: such a wish is dropped when a newer one waits.
    Set { target: Target, want: Want, moving: bool },
    Scene(String),
    /// All lamps go off, but no plug. With the time what was lit is kept, to come back to it; else what was kept before still counts.
    AllOff(Option<u64>),
    /// These lamps as they were when everything went off, and when that was.
    Again(u64, Lights),
    /// Which WiZ lamps there are.
    Lamps(Vec<wiz::Lamp>),
    /// What the lamps are looked at for; so often are they read.
    Watch(Eyes),
    /// Sync is about to start: remember what the lamps show. Answers when done.
    Remember(AreaName, Sender<()>),
    /// Sync has started. The rooms are those chosen by the user, or `None` for those around the television.
    Dim { area: AreaName, rooms: Option<Vec<String>>, level: u32 },
    /// Sync seems to have ended: keeps in mind how the Bridge has left the lamps, to know later what somebody has switched.
    Look,
    /// Sync has ended.
    Restore(Around),
    /// The app was paired with this Bridge once more. What is remembered of its lamps stays.
    Paired(Paired),
    /// This device has another address now, so the connection from before is dead. `true`: the Bridge has perhaps another one too, so it is
    /// looked for at once.
    Anew(bool),
    /// Only the last: it is looked for at once when it does not answer.
    AtOnce,
    /// Not used any more.
    End,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Connecting,
    Ready,
    Failed(Error),
}

impl Phase {
    /// The Bridge itself has said something. Another certificate comes from somebody else.
    pub fn is_answer(&self) -> bool {
        matches!(self, Phase::Ready | Phase::Failed(Error::NotPaired | Error::Busy | Error::Refused(_)))
    }

    /// It does not know the app any more, or another one is at its address. `far`: this device is perhaps in another network, and then that one
    /// is only a stranger.
    pub fn is_forgotten(&self, far: bool) -> bool {
        *self == Phase::Failed(Error::NotPaired) || !far && *self == Phase::Failed(Error::WrongCertificate)
    }
}

#[derive(Clone, Default)]
pub struct Shared {
    pub phase: Phase,
    pub home: Home,
    pub lights: Lights,
    /// The last command was refused.
    pub refused: bool,
    /// It has not answered for a while, so nobody knows what its lamps show.
    pub gone: bool,
    /// Commands of the user that wait for their turn. Until then the window shows what was asked for.
    waiting: u32,
    /// Lamps are coming back after a film.
    pub restoring: bool,
    pub before: Before,
    /// What lamps showed before a film.
    memory: Option<Memory>,
    /// How often everything was switched off. What was under way before that counts no more.
    offs: u32,
    /// How often this device has got another address. What was asked before that counts no more.
    moves: u32,
    /// When the lamps have answered last, by the clock on the wall.
    read_at: u64,
    /// Everything went off during a film, and some lamps have to be told once more.
    darkens: bool,
}

impl Shared {
    /// Lamps are coming back, or commands of the user wait for their turn.
    pub fn busy(&self) -> bool {
        self.restoring || self.darkens || self.waiting > 0
    }

    /// The window has rested or has just been opened, and the lamps have not been asked since. That takes a moment.
    pub fn is_old(&self) -> bool {
        !self.gone && now().saturating_sub(self.read_at) > 6
    }

    /// It is kept what lamps showed before a film.
    pub fn remembers(&self) -> bool {
        self.memory.is_some()
    }

    /// Lamps were lit during the film, and all of them are dark now: somebody has switched them off. Those that go off for a film say nothing.
    pub fn went_dark(&self) -> bool {
        let dimmed = self.memory.iter().flat_map(|m| &m.others).filter(|(_, level)| *level > 0.0).map(|(l, _)| l);
        let mut lit = self.memory.iter().flat_map(|m| &m.area).chain(dimmed).filter(|l| l.on && l.is_lamp()).peekable();
        lit.peek().is_some() && lit.all(|l| self.lights.get(&l.id).is_some_and(|l| !l.on))
    }

    /// The lamps that are lit. Of a Bridge that does not answer nobody knows it.
    pub fn lit(&self) -> Lights {
        if self.gone { Lights::new() } else { self.lit_in(&self.lights) }
    }

    /// Those that are lit in `lights`; what a film has changed as it was before it.
    fn lit_in(&self, lights: &Lights) -> Lights {
        let mut lit: Lights = lights.iter().filter(|(_, l)| l.on && l.is_lamp()).map(|(id, l)| (id.clone(), l.clone())).collect();
        for l in self.changed_in(lights) {
            if l.on { lit.insert(l.id.clone(), l.clone()) } else { lit.remove(&l.id) };
        }
        lit
    }

    /// The lamps that show what a film wants, as they were before it.
    fn changed_in(&self, lights: &Lights) -> Vec<&Light> {
        self.memory.iter().flat_map(|m| to_restore(&m.others, lights).into_iter().chain(&m.area)).filter(|l| l.is_lamp()).collect()
    }

    /// These are about to go off. When a film has changed them, they come back as they were before it.
    fn keep_changed(&mut self, ids: &BTreeSet<String>) {
        let changed: Lights = self.changed_in(&self.lights).into_iter().filter(|l| l.on && ids.contains(&l.id)).map(|l| (l.id.clone(), l.clone())).collect();
        self.before.changed.extend(changed);
    }

    /// Everything comes back as it was at `since`: nobody offers that once more, also when it was noted only after the key was pressed.
    fn used_up(&mut self, since: u64) {
        self.before.all.take_if(|all| all.0 == since);
    }

    /// Everything is about to go off, and perhaps lamps are lit that the window did not know of.
    fn note(&mut self, since: Option<u64>, lights: &Lights) {
        let lit = self.lit_in(lights);
        if let Some(since) = since.filter(|_| !lit.is_empty()) {
            // The key pressed twice: lamps that are still on their way are known better from the first time.
            let first = self.before.all.take().filter(|all| since.saturating_sub(all.0) < 10);
            let (since, mut all) = first.unwrap_or((since, Lights::new()));
            for (id, l) in &lit {
                all.entry(id.clone()).or_insert_with(|| l.clone());
            }
            (self.before.all, self.before.film) = (Some((since, all)), false);
        }
        for (id, l) in lit {
            self.before.dark.entry(id).or_insert(l);
        }
    }

    /// What this switches.
    fn switched(&self, target: &Target) -> Vec<&Light> {
        match target {
            Target::Room(group) => self.home.rooms.iter().find(|r| r.group == *group).map(|r| r.switched(&self.lights)).unwrap_or_default(),
            Target::Lamp(id) => self.lights.get(id).into_iter().collect(),
        }
    }

    fn ask(&mut self, cmd: &Cmd) {
        match cmd {
            Cmd::Paired(_) => self.phase = Phase::Connecting,
            Cmd::Anew(_) => (self.phase, self.moves) = (Phase::Connecting, self.moves + 1),
            Cmd::Set { target, want, .. } => {
                let switched = self.switched(target);
                let lights: BTreeSet<String> = match want.on {
                    Some(_) => switched.iter().map(|l| l.id.clone()).collect(),
                    None => self.home.lights_of(target),
                };
                match want.on {
                    Some(true) if switched.iter().all(|l| !l.on) => {
                        let comes: Lights = self.before.comes(&switched).into_iter().map(|l| (l.id.clone(), Light { on: true, ..l })).collect();
                        self.lights.values_mut().for_each(|l| if let Some(c) = comes.get(&l.id) { l.become_like(c); l.ask(want) });
                    }
                    Some(false) if matches!(target, Target::Room(_)) && switched.iter().any(|l| l.on) => {
                        let lit: Lights = switched.iter().filter(|l| l.on).map(|l| (l.id.clone(), (*l).clone())).collect();
                        // In a room that is dark already the note stays: a zone may reach over several rooms.
                        let anew: BTreeSet<&String> = self.home.rooms.iter().filter(|r| !r.zone && r.has(&lit)).flat_map(|r| &r.lights).filter(|id| lights.contains(*id)).collect();
                        self.before.dark.retain(|id, _| !anew.contains(id));
                        self.before.dark.extend(lit);
                        self.keep_changed(&lights);
                        self.lights.values_mut().filter(|l| lights.contains(&l.id)).for_each(|l| l.on = false);
                    }
                    Some(false) => {
                        self.keep_changed(&lights);
                        self.lights.values_mut().filter(|l| lights.contains(&l.id)).for_each(|l| l.ask(want));
                    }
                    _ => self.lights.values_mut().filter(|l| lights.contains(&l.id)).for_each(|l| l.ask(want)),
                }
                let Home { rooms, scenes, .. } = &mut self.home;
                let touched = |s: &&mut Scene| rooms.iter().any(|r| r.id == s.room && !r.lights.is_disjoint(&lights));
                scenes.iter_mut().filter(touched).for_each(|s| s.running = false);
                self.waiting += 1;
            }
            Cmd::Scene(id) => {
                let Self { home, lights, .. } = self;
                let room = home.scenes.iter().find(|s| s.id == *id).map(|s| s.room.clone());
                for s in home.scenes.iter_mut().filter(|s| Some(&s.room) == room.as_ref()) {
                    s.running = s.id == *id;
                    if s.running {
                        s.lights.iter().for_each(|to| if let Some(l) = lights.get_mut(&to.id) { l.become_like(to) });
                    }
                }
                self.waiting += 1;
            }
            Cmd::AllOff(since) => {
                let lit = self.lit();
                self.before.dark.extend(lit.clone());
                self.keep_changed(&lit.keys().cloned().collect());
                if let Some(since) = since.filter(|_| !lit.is_empty()) {
                    (self.before.all, self.before.film) = (Some((since, lit)), false);
                }
                self.darkens = self.memory.as_ref().is_some_and(|m| !m.area.is_empty()) || self.lights.values().any(|l| l.streaming);
                self.lights.values_mut().filter(|l| l.is_lamp()).for_each(|l| l.on = false);
                self.home.scenes.iter_mut().for_each(|s| s.running = false);
                self.waiting += 1;
                self.offs += 1;
            }
            Cmd::Again(_, lamps) => {
                self.before.all = None;
                self.lights.values_mut().for_each(|l| if let Some(before) = lamps.get(&l.id) { l.become_like(before) });
                self.waiting += 1;
            }
            Cmd::Restore(_) => self.restoring = true,
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct Handle {
    pub id: String,
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
}

/// Talks to nobody.
#[cfg(test)]
pub fn demo(id: &str) -> Handle {
    Handle { id: id.into(), tx: channel().0, shared: Default::default() }
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        self.shared().ask(&cmd);
        let _ = self.tx.send(cmd);
    }

    pub fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }
}

/// `moved` is told the new address when the Bridge has got another one.
pub fn start(paired: Paired, repaint: impl Fn() + Send + 'static, moved: impl Fn(&str) + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let handle = Handle { id: paired.id.clone(), tx, shared: shared.clone() };
    std::thread::spawn(move || Worker::new(paired, rx, shared, Box::new(repaint), Box::new(moved)).run());
    handle
}

/// Time between two requests to single lamps; the Bridge takes about ten in a second.
const PACE: Duration = Duration::from_millis(100);
/// How often the lamps follow a slider that is being moved; the Bridge takes about one request in a second for a room.
pub const MOVING_ROOM: Duration = Duration::from_millis(1000);
pub const MOVING_LAMP: Duration = Duration::from_millis(250);
/// Rooms and names change seldom.
const READ_ALL: Duration = Duration::from_secs(300);
/// How long a memory is worth something when the app was closed in between.
const FORGET: u64 = 6 * 3600;
/// How long after a film the lamps around the television may still come back, when the Bridge did not answer at its end.
const LATE: u64 = 120;
/// Until a dimmed lamp has arrived at its brightness.
const FADE: Duration = Duration::from_secs(4);
/// How long the way back to what was lit before everything went off is offered.
pub const DAY: u64 = 24 * 3600;
/// How long lamps that the Sync Box leads may take to become free after sync has ended.
const LET_GO: Duration = Duration::from_secs(12);

/// What of a film could not be done, because the Bridge did not answer. It is tried again as soon as it does.
enum Open {
    Remember(AreaName),
    /// Since when.
    Restore(Around, u64),
}

/// Lamps that the Sync Box still led when everything went off. They go off as soon as it lets go of them, and then the Bridge brings them
/// back once more, so this is done several times.
struct Darken {
    lamps: BTreeSet<String>,
    until: Instant,
    times: u8,
}

/// What waits for a thread that switches lamps.
struct Inbox {
    rx: Receiver<Cmd>,
    queue: VecDeque<Cmd>,
    shared: Arc<Mutex<Shared>>,
}

impl Inbox {
    /// The next command. What the hand on a slider or another press has overtaken in the meantime is left out.
    fn next(&mut self, limit: Duration) -> Result<Cmd, RecvTimeoutError> {
        loop {
            self.queue.extend(self.rx.try_iter());
            let Some(cmd) = self.queue.pop_front() else { return self.rx.recv_timeout(limit) };
            // Holding an arrow key sends many wishes too, each of them as the last one.
            let overtaken = |target: &Target, want: &Want| self.queue.iter().any(|c| matches!(c, Cmd::Set { target: t, want: w, .. } if t == target && want.within(w)));
            match &cmd {
                Cmd::Set { target, want, .. } if overtaken(target, want) => {
                    let mut s = self.shared.lock().unwrap();
                    s.waiting = s.waiting.saturating_sub(1);
                }
                _ => return Ok(cmd),
            }
        }
    }

    /// Waits while the app rests and nothing is `to_do`. False when the thread shall end.
    fn sleep(&mut self, to_do: impl Fn() -> bool) -> bool {
        while rest::rests() && !to_do() && self.queue.is_empty() {
            match self.rx.recv_timeout(Duration::from_secs(1)) {
                Ok(cmd) => self.queue.push_back(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        true
    }
}

/// The files with what the lamps of a Bridge showed: before a film, and before they went off.
struct Files {
    id: String,
    shared: Arc<Mutex<Shared>>,
    before: Before,
}

impl Files {
    /// Reads them, and shows what is in them.
    fn open(id: &str, shared: Arc<Mutex<Shared>>) -> Self {
        let mut files = Self { id: id.to_lowercase(), shared, before: Before::default() };
        let read = |name: &str| std::fs::read(files.path(name)?).ok();
        let memory = read("").and_then(|data| serde_json::from_slice::<Memory>(&data).ok()).filter(|m| !m.is_empty() && now().saturating_sub(m.since) < FORGET);
        let before = read("lit-").and_then(|data| serde_json::from_slice::<Before>(&data).ok()).unwrap_or_default();
        files.before = before.clone();
        {
            let mut s = files.shared.lock().unwrap();
            (s.memory, s.before) = (memory, before);
            s.before.all.take_if(|(since, _)| now().saturating_sub(*since) > DAY);
        }
        files
    }

    fn path(&self, name: &str) -> Option<std::path::PathBuf> {
        config::file(&format!("{}{name}{}.json", config::LAMPS, self.id))
    }

    /// `None` when there is nothing to keep.
    fn write(&self, name: &str, what: Option<serde_json::Result<Vec<u8>>>) {
        let Some(path) = self.path(name) else { return };
        let result = match what {
            Some(data) => data.map_err(std::io::Error::other).and_then(|data| config::write_private(&path, &data)),
            None => std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        if let Err(e) = result {
            eprintln!("cannot keep what the lamps showed: {e}");
        }
    }

    /// What the lamps showed before a film.
    fn keep(&self, memory: Option<&Memory>) {
        let memory = memory.filter(|m| !m.is_empty());
        self.shared.lock().unwrap().memory = memory.cloned();
        self.write("", memory.map(serde_json::to_vec));
    }

    /// Which lamps went off together, when that has changed.
    fn keep_before(&mut self) {
        let before = self.shared.lock().unwrap().before.clone();
        if before != self.before {
            self.write("lit-", (before != Before::default()).then(|| serde_json::to_vec(&before)));
            self.before = before;
        }
    }
}

struct Worker {
    inbox: Inbox,
    files: Files,
    shared: Arc<Mutex<Shared>>,
    repaint: Box<dyn Fn() + Send>,
    moved: Box<dyn Fn(&str) + Send>,
    client: Arc<Client>,
    paired: Paired,
    memory: Option<Memory>,
    open: Option<Open>,
    /// The dimming that goes with the film, as long as it could not be done.
    undimmed: Option<(AreaName, Option<Vec<String>>, f64)>,
    dimmed: Option<Instant>,
    darken: Option<Darken>,
    /// How often everything was off, as far as it is done.
    offs: u32,
    /// The lamps as the Bridge has reported them last, without what was asked for since.
    seen: Lights,
    /// The lamps right after the film.
    after: Option<Lights>,
    watched: Eyes,
    /// When everything was last read.
    all_read: Option<Instant>,
    silent_since: Option<Instant>,
    failed_since: Option<Instant>,
    /// It is looked for elsewhere as soon as it does not answer.
    at_once: bool,
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Worker {
    fn new(paired: Paired, rx: Receiver<Cmd>, shared: Arc<Mutex<Shared>>, repaint: Box<dyn Fn() + Send>, moved: Box<dyn Fn(&str) + Send>) -> Self {
        let client = Arc::new(Client::new(&paired.host, Some(paired.key.clone()), paired.cert_sha256.clone()));
        let inbox = Inbox { rx, queue: VecDeque::new(), shared: shared.clone() };
        let files = Files::open(&paired.id, shared.clone());
        let memory = shared.lock().unwrap().memory.clone();
        Self { inbox, files, shared, repaint, moved, client, paired, memory, open: None, undimmed: None, dimmed: None, darken: None, offs: 0, seen: Lights::new(), after: None, watched: Eyes::Away, all_read: None, silent_since: None, failed_since: None, at_once: false }
    }

    fn change(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.shared.lock().unwrap());
        (self.repaint)();
    }

    /// Waits while the app rests. False when the thread shall end.
    fn sleep(&mut self) -> bool {
        // What is still to be done waits too when the Bridge has been out of reach for long: the phone is somewhere else.
        let open = self.open.is_some() || self.undimmed.is_some() || self.darken.is_some();
        let failed = self.failed_since;
        self.inbox.sleep(|| open && failed.is_none_or(|t| t.elapsed() < Duration::from_secs(LATE)))
    }

    fn run(mut self) {
        while self.sleep() {
            let read = self.read();
            if let Ok(lights) = &read {
                self.go_dark(lights);
                self.make_up();
            }
            self.files.keep_before();
            let pause = match (read.is_ok(), self.watched) {
                (true, _) if self.open.is_some() || self.undimmed.is_some() || self.darken.is_some() => Duration::from_secs(1),
                (true, Eyes::Lights) => Duration::from_secs(2),
                (true, Eyes::Theme) => Duration::from_secs(4),
                (true, Eyes::Away) => Duration::from_secs(10),
                (false, _) => Duration::from_secs(5),
            };
            match self.inbox.next(pause) {
                Ok(Cmd::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(cmd @ (Cmd::Anew(_) | Cmd::AtOnce)) => self.handle(cmd),
                Ok(cmd) => {
                    self.handle(cmd);
                    // The Bridge reports a change only after a moment. Until then the window shows what was asked for.
                    while let Ok(cmd) = self.inbox.next(Duration::from_millis(1200)) {
                        if matches!(cmd, Cmd::End) {
                            return;
                        }
                        self.handle(cmd);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Reads the lamps, now and then also the rooms.
    fn read(&mut self) -> Result<Lights, Error> {
        // Lamps that are shown without a room may get one at any moment, in another app.
        let often = self.watched == Eyes::Lights && !self.shared.lock().unwrap().home.loose.is_empty();
        let whole = self.all_read.is_none_or(|t| t.elapsed() > if often { Duration::from_secs(20) } else { READ_ALL });
        let moves = self.shared.lock().unwrap().moves;
        let client = self.client.clone();
        let result = net::unless(|| self.shared.lock().unwrap().moves != moves, move || if whole {
            client.get("").map(|data| (Some(Home::read(&data)), data.iter().filter(|v| v["type"] == "light").filter_map(Light::read).map(|l| (l.id.clone(), l)).collect()))
        } else {
            client.lights().map(|l| (None, l))
        });
        let Some(result) = result else {
            return Err(Error::Offline("another network".into()));
        };
        match result {
            Ok((home, lights)) => {
                (self.silent_since, self.failed_since, self.at_once) = (None, None, false);
                let old = std::mem::replace(&mut self.seen, lights.clone());
                let mut taken = false;
                let fading = self.dimmed.is_some_and(|t| t.elapsed() < FADE);
                self.change(|s| {
                    (s.gone, s.read_at) = (false, now());
                    s.phase = Phase::Ready;
                    if let Some(home) = home.filter(|_| s.waiting == 0 || s.home.rooms.is_empty()) {
                        (s.home, taken) = (home, true);
                    }
                    if s.waiting == 0 {
                        s.lights = Lights::clone(&lights);
                        // The Bridge reports them as they were before the film, but they are about to go off.
                        s.lights.values_mut().filter(|l| self.darken.as_ref().is_some_and(|d| d.lamps.contains(&l.id))).for_each(|l| l.on = false);
                        // A lamp that is just being dimmed counts as dimmed. What it shows on its way would be taken for a choice of somebody.
                        for (before, level) in self.memory.iter().filter(|_| fading).flat_map(|m| &m.others) {
                            if let Some(l) = s.lights.get_mut(&before.id).filter(|l| l.on && l.brightness > Some(*level) && l.brightness <= before.brightness) {
                                l.brightness = Some(*level);
                            }
                        }
                        s.before.clear(&s.home, &old, &s.lights);
                    }
                });
                if taken {
                    self.all_read = Some(Instant::now());
                }
                Ok(lights)
            }
            Err(e) => {
                self.all_read = None;
                self.failed_since.get_or_insert_with(Instant::now);
                let long = e == Error::NotPaired || self.silent_since.is_some_and(|t| t.elapsed() > Duration::from_secs(15));
                self.change(|s| {
                    s.phase = Phase::Failed(e.clone());
                    s.gone |= long;
                });
                let patience = Duration::from_secs(if self.at_once { 0 } else { 20 });
                if matches!(e, Error::Offline(_) | Error::WrongCertificate) && self.silent_since.get_or_insert_with(Instant::now).elapsed() >= patience {
                    (self.silent_since, self.at_once) = (None, false);
                    self.look_elsewhere();
                }
                Err(e)
            }
        }
    }

    /// The router may have given the Bridge another address. The pinned certificate proves that it is the same one, before the key is sent.
    fn look_elsewhere(&mut self) {
        // Nobody waits for this search: without a network it ends, and the known address is asked again.
        for s in services(&["_hue._tcp"], Duration::from_secs(3), Duration::ZERO, false) {
            let host = s.ip.to_string();
            let client = Client::new(&host, Some(self.paired.key.clone()), self.paired.cert_sha256.clone());
            if host != self.paired.host && client.about().is_ok_and(|a| a.id == self.paired.id) {
                (self.moved)(&host);
                self.paired.host = host;
                self.client = Arc::new(client);
                return;
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        let waited = u32::from(matches!(cmd, Cmd::Set { .. } | Cmd::Scene(_) | Cmd::AllOff(_) | Cmd::Again(..)));
        if waited > 0 {
            self.files.keep_before(); // before the first lamp changes
        }
        if waited > 0 && self.shared.lock().unwrap().home.scenes.iter().any(|s| s.clock) {
            self.all_read = None; // only the Bridge knows whether it still follows the clock
        }
        let result = match cmd {
            Cmd::Set { target, want, moving } => self.switch(&target, &want, moving),
            Cmd::Scene(id) => {
                let home = self.shared.lock().unwrap().home.clone();
                home.scenes.iter().find(|s| s.id == id).map_or(Ok(()), |scene| {
                    let room = || home.rooms.iter().find(|r| r.id == scene.room).map(|r| r.lights.clone()).unwrap_or_default();
                    let led = self.darkens_no_more(&if scene.clock { room() } else { scene.lights.iter().map(|l| l.id.clone()).collect() });
                    if scene.clock {
                        let lamps = room();
                        self.asked(&lamps, |_| ());
                        if let Some(m) = &mut self.memory {
                            m.clocks.push((id.clone(), lamps));
                            self.keep();
                        }
                    } else {
                        let lamps = scene.lights.iter().map(|l| l.id.clone()).collect();
                        self.asked(&lamps, |l| if let Some(to) = scene.lights.iter().find(|to| to.id == l.id) { l.become_like(to) });
                    }
                    let (what, body) = scene.recall();
                    let result = self.client.put(&what, &body);
                    self.once_more(led, result)
                })
            }
            Cmd::AllOff(since) => {
                self.offs = self.shared.lock().unwrap().offs;
                self.all_off(since)
            }
            Cmd::Again(since, lamps) => {
                self.change(|s| s.used_up(since));
                let ids: BTreeSet<String> = lamps.keys().cloned().collect();
                let led = self.darkens_no_more(&ids);
                self.asked(&ids, |l| if let Some(before) = lamps.get(&l.id) { l.become_like(before) });
                let known: Vec<&Light> = lamps.values().filter(|l| self.seen.is_empty() || self.seen.contains_key(&l.id)).collect();
                let result = self.light_up(&known, &Want::on(true));
                if result.as_ref().is_err_and(passes) {
                    self.change(|s| s.before.all = s.before.all.take().or(Some((since, lamps)))); // it can be tried again
                }
                self.once_more(led, result)
            }
            Cmd::Watch(on) => {
                self.watched = on;
                if on == Eyes::Lights {
                    self.all_read = None; // rooms and scenes may be new
                }
                return;
            }
            Cmd::Look => {
                std::thread::sleep(Duration::from_secs(1)); // the Bridge's own setting for the end of the film comes a moment later
                self.after = self.read().ok().filter(|l| !l.values().any(|l| l.streaming)); // else it is not known what comes
                return;
            }
            Cmd::Remember(area, done) => {
                (self.undimmed, self.after, self.darken) = (None, None, None);
                self.remember(area);
                let _ = done.send(());
                return;
            }
            Cmd::Dim { area, rooms, level } => self.dim(area, rooms, f64::from(level)),
            Cmd::Restore(around) => {
                // What of the film was not done yet is not needed any more.
                (self.open, self.undimmed) = (None, None);
                let result = self.restore(around, now());
                self.change(|s| s.restoring = false);
                result
            }
            Cmd::Paired(paired) => {
                self.client = Arc::new(Client::new(&paired.host, Some(paired.key.clone()), paired.cert_sha256.clone()));
                (self.paired, self.all_read, self.silent_since) = (paired, None, None);
                self.change(|s| (s.phase, s.refused) = (Phase::Connecting, false));
                return;
            }
            Cmd::AtOnce => return self.at_once = true,
            Cmd::Anew(away) => {
                self.client = Arc::new(Client::new(&self.paired.host, Some(self.paired.key.clone()), self.paired.cert_sha256.clone()));
                (self.all_read, self.silent_since, self.at_once) = (None, None, away);
                return self.change(|s| s.phase = Phase::Connecting);
            }
            Cmd::Lamps(_) | Cmd::End => return,
        };
        self.files.keep_before();
        let darkens = self.darken.is_some();
        self.change(|s| {
            s.darkens = darkens || s.darkens && s.offs != self.offs;
            s.refused = result.is_err();
            s.waiting = s.waiting.saturating_sub(waited);
            // Nothing has reached the lamps, so the window does not go on showing what was asked for.
            if waited > 0 && s.waiting == 0 && result.as_ref().is_err_and(passes) {
                s.lights = self.seen.clone();
            }
        });
    }

    /// Everything was switched off in the meantime, so what is under way ends.
    fn is_overruled(&self) -> bool {
        self.shared.lock().unwrap().offs != self.offs
    }

    /// Sleeps, but not when everything is switched off.
    fn pause(&self, long: Duration) {
        let end = Instant::now() + long;
        while !self.is_overruled() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())));
        }
    }

    /// Switches a room or a lamp, or changes what it shows. A room is spoken to as a whole where that leaves its plugs as they are and lights
    /// nothing that was dark before.
    fn switch(&mut self, target: &Target, want: &Want, moving: bool) -> Result<(), Error> {
        let (lamps, plugs, comes) = {
            let s = self.shared.lock().unwrap();
            let switched = s.switched(target);
            let plugs: Vec<String> = s.home.lights_of(target).into_iter().filter(|id| !switched.iter().any(|l| l.id == *id)).collect();
            // The window shows already what was asked for.
            let comes = s.before.comes(&switched.iter().map(|l| self.seen.get(&l.id).unwrap_or(l)).collect::<Vec<_>>());
            (switched.into_iter().cloned().collect::<Vec<Light>>(), plugs, comes)
        };
        let ids: BTreeSet<String> = if want.on.is_some() { lamps.iter().map(|l| l.id.clone()).collect() } else { self.shared.lock().unwrap().home.lights_of(target) };
        let led = self.darkens_no_more(&ids);
        let lit: BTreeSet<&String> = comes.iter().map(|l| &l.id).collect();
        self.asked(&ids, |l| if want.on != Some(true) || lit.contains(&l.id) { l.ask(want) });
        let (what, pace) = match target {
            Target::Room(group) => (format!("/grouped_light/{group}"), MOVING_ROOM),
            Target::Lamp(id) => (format!("/light/{id}"), MOVING_LAMP),
        };
        let same = |l: &Light| self.seen.get(&l.id).is_none_or(|now| shows_still(now, l));
        // A plug that is already as it would become does not matter.
        let whole = |on: bool| plugs.iter().all(|id| self.seen.get(id).is_some_and(|p| p.on == on));
        let result = match want.on {
            Some(true) if !(comes.len() == lamps.len() && comes.iter().all(same) && whole(true)) => self.light_up(&comes.iter().collect::<Vec<_>>(), want),
            Some(false) if !whole(false) => {
                let mut order: Vec<&Light> = lamps.iter().collect();
                order.sort_by_key(|l| !lit.contains(&l.id)); // first those that are lit for certain
                self.write(order.into_iter().map(|l| (l.id.as_str(), want.write(), None)))
            }
            _ => {
                let mut body = want.write();
                if moving {
                    body["dynamics"] = json!({"duration": pace.as_millis() as u64}); // until the next one comes
                }
                self.client.put(&what, &body)
            }
        };
        self.once_more(led && want.on == Some(true), result)
    }

    /// Somebody wants these lamps lit again right after everything went off. Gives whether the Sync Box has led some of them until then.
    fn darkens_no_more(&mut self, ids: &BTreeSet<String>) -> bool {
        let Some(d) = &mut self.darken else { return false };
        let all = d.lamps.len();
        d.lamps.retain(|id| !ids.contains(id));
        d.lamps.len() < all
    }

    /// The Bridge brings the lamps that were led by the Sync Box to a setting of its own a moment later, so they are told once more then.
    fn once_more(&mut self, led: bool, result: Result<(), Error>) -> Result<(), Error> {
        if led && result.is_ok() { self.restore(Around::All, now()) } else { result }
    }

    /// Switches these on, one after the other, with what they showed, as far as nothing else is wanted. A lamp keeps that by itself while it is
    /// off, so it is told only when it shows something else by now.
    fn light_up(&self, lamps: &[&Light], want: &Want) -> Result<(), Error> {
        let to = lamps.iter().map(|l| {
            if self.seen.get(&l.id).is_none_or(|now| shows_still(now, l)) {
                return (l.id.as_str(), want.write(), None);
            }
            let mut to = Light { on: true, ..(*l).clone() };
            to.ask(want);
            (l.id.as_str(), to.write(true), to.gradient.is_some().then(|| to.write(false)))
        });
        self.write(to)
    }

    /// Everything goes off that is a lamp. With a plug that is on they are spoken to one by one.
    fn all_off(&mut self, since: Option<u64>) -> Result<(), Error> {
        let now = self.read();
        if let Ok(now) = &now {
            self.change(|s| s.note(since, now));
            self.files.keep_before();
        }
        // Also without an answer: nothing shall be lit after the film.
        if let Some(m) = &mut self.memory {
            m.clocks.clear();
            m.area.iter_mut().chain(m.others.iter_mut().map(|o| &mut o.0)).for_each(|l| l.on = false);
            self.keep();
        }
        let now = now?;
        // Perhaps the Sync Box has let go of them a moment ago, and the Bridge's own setting is still to come.
        let area = self.memory.iter().flat_map(|m| &m.area).map(|l| &l.id);
        let led: BTreeSet<String> = now.values().filter(|l| l.streaming).map(|l| &l.id).chain(area).filter(|id| now.get(*id).is_some_and(Light::is_lamp)).cloned().collect();
        if !led.is_empty() && self.memory.is_none() {
            self.memory = Some(Memory { since: self::now(), area: led.iter().map(|id| Light { on: false, ..now[id].clone() }).collect(), ..Default::default() });
            self.keep();
        }
        self.darken = (!led.is_empty()).then(|| Darken { lamps: led, until: Instant::now() + LET_GO, times: 4 });
        let all = self.shared.lock().unwrap().home.all.clone().filter(|_| !now.values().any(|l| l.on && !l.is_lamp()));
        let off = json!({"on": {"on": false}});
        let result = match all {
            Some(all) => self.client.put(&format!("/grouped_light/{all}"), &off),
            None => self.write(now.values().filter(|l| l.on && l.is_lamp()).map(|l| (l.id.as_str(), off.clone(), None))),
        };
        if result.is_ok() && self.darken.is_none() {
            self.memory = None; // what was before the film does not come back by itself any more
            self.keep();
        }
        result
    }

    /// The lamps that the Sync Box has led go off as soon as it has let go of them.
    fn go_dark(&mut self, lights: &Lights) {
        let Some(mut d) = self.darken.take() else { return };
        let led = d.lamps.iter().any(|id| lights.get(id).is_some_and(|l| l.streaming));
        if !led || Instant::now() > d.until {
            let _ = self.write(d.lamps.iter().map(|id| (id.as_str(), json!({"on": {"on": false}}), None)));
            d.times -= 1;
        }
        self.darken = (d.times > 0 && !d.lamps.is_empty()).then_some(d);
        if self.darken.is_none() {
            self.memory = None;
            self.keep();
            self.change(|s| s.darkens = false);
        }
    }

    fn asked(&mut self, lamps: &BTreeSet<String>, change: impl FnMut(&mut Light)) {
        if let Some(m) = &mut self.memory {
            m.asked(lamps, change);
            self.keep();
        }
    }

    /// The Bridge answers again: does what is still open from the film.
    fn make_up(&mut self) {
        match self.open.take() {
            Some(Open::Remember(area)) => self.remember(area),
            Some(Open::Restore(around, since)) => {
                let around = if now().saturating_sub(since) > LATE { Around::Leave } else if around == Around::All { Around::Lit } else { around };
                let _ = self.restore(around, since);
            }
            None => {}
        }
        if self.open.is_none()
            && let Some((area, rooms, level)) = self.undimmed.take()
        {
            let _ = self.dim(area, rooms, level);
        }
    }

    /// Keeps what the lamps show. During a film the Bridge goes on reporting the values from before it, so this is also right when sync was
    /// started somewhere else.
    fn remember(&mut self, area: AreaName) {
        // The end of the last film has not reached the lamps yet: they still show that, and the memory is the truth.
        let unfinished = matches!(self.open.take(), Some(Open::Restore(..)));
        if let Some(rest) = self.dimmed.and_then(|t| FADE.checked_sub(t.elapsed())) {
            self.pause(rest); // a lamp on its way looks as if somebody had changed it
        }
        let Ok(lights) = self.read() else {
            self.open = (!unfinished).then_some(Open::Remember(area));
            return;
        };
        let around = self.shared.lock().unwrap().home.area(&area.on(&self.paired.id));
        let old = self.memory.take().unwrap_or_default();
        // Lamps that are still dimmed from before keep what is remembered of them, also when the Sync Box takes them over now.
        let dimmed: BTreeSet<String> = to_restore(&old.others, &lights).iter().map(|l| l.id.clone()).collect();
        let before = |l: &Light| old.others.iter().find(|o| o.0.id == l.id && dimmed.contains(&l.id)).map_or(l, |o| &o.0).clone();
        let area = if unfinished { old.area } else { lights.values().filter(|l| around.contains(&l.id)).map(before).collect() };
        let clocks = old.clocks;
        let others = old.others.into_iter().filter(|o| dimmed.contains(&o.0.id)).collect();
        self.memory = Some(Memory { since: now(), area, others, clocks });
        self.keep();
    }

    fn keep(&self) {
        self.files.keep(self.memory.as_ref());
    }

    fn dim(&mut self, area: AreaName, rooms: Option<Vec<String>>, level: f64) -> Result<(), Error> {
        let lights = match self.read() {
            Ok(l) if self.open.is_none() => l,
            other => {
                self.undimmed = Some((area, rooms, level)); // after the lamps are remembered
                return other.map(drop);
            }
        };
        let home = self.shared.lock().unwrap().home.clone();
        let area = area.on(&self.paired.id);
        let dim: Vec<Light> = to_dim(&home, &lights, &home.area(&area), &home.dimmed_rooms(&area, rooms.as_ref()), level).into_iter().cloned().collect();
        let memory = self.memory.get_or_insert_with(|| Memory { since: now(), ..Default::default() });
        let dim: Vec<Light> = dim.into_iter().filter(|l| !memory.others.iter().any(|o| o.0.id == l.id)).collect();
        memory.others.extend(dim.iter().map(|l| (l.clone(), level)));
        self.keep(); // before the first lamp changes
        self.dimmed = Some(Instant::now());
        let body = if level > 0.0 { json!({"dimming": {"brightness": level}, "dynamics": {"duration": 2000}}) } else { json!({"on": {"on": false}}) };
        self.write(dim.iter().map(|l| (l.id.as_str(), body.clone(), None)))
    }

    /// One lamp after the other. A lamp that refuses does not stop the others, a Bridge that does not answer does.
    /// The second request is for the case that the first one is refused.
    fn write<'a>(&self, lamps: impl Iterator<Item = (&'a str, Value, Option<Value>)>) -> Result<(), Error> {
        let mut result = Ok(());
        for (id, body, simpler) in lamps {
            if self.is_overruled() {
                break;
            }
            let what = format!("/light/{id}");
            let mut written = self.client.put(&what, &body);
            if let (Err(Error::Refused(_)), Some(simpler)) = (&written, simpler) {
                written = self.client.put(&what, &simpler);
            }
            if written.as_ref().is_err_and(passes) {
                return written;
            }
            result = result.and(written);
            std::thread::sleep(PACE);
        }
        result
    }

    /// Brings the lamps back to what is remembered. Without an answer of the Bridge that stays open.
    fn restore(&mut self, around: Around, since: u64) -> Result<(), Error> {
        let Some(memory) = self.memory.take() else { return Ok(()) };
        if let Some(rest) = self.dimmed.take().and_then(|t| FADE.checked_sub(t.elapsed())) {
            self.pause(rest); // a lamp on its way looks as if somebody had changed it
        }
        let result = self.bring_back(&memory, around);
        if result.as_ref().is_err_and(passes) {
            self.memory = Some(memory);
            self.open = Some(Open::Restore(around, since));
        }
        self.keep();
        result
    }

    fn bring_back(&mut self, memory: &Memory, around: Around) -> Result<(), Error> {
        let mut lights = self.read()?;
        let dark = |l: &Light| l.on && lights.get(&l.id).is_some_and(|n| !n.on);
        // Whatever was dimmed for the film and has gone off since comes back later as it was before the film.
        let changed: Lights = memory.others.iter().filter(|(l, level)| *level > 0.0 && dark(l)).map(|(l, _)| (l.id.clone(), l.clone())).collect();
        // What the film has switched off is not lit long after it, but offered.
        let off: Lights = memory.others.iter().filter(|(l, level)| around == Around::Leave && *level == 0.0 && dark(l)).map(|(l, _)| (l.id.clone(), l.clone())).collect();
        self.change(|s| {
            s.before.changed.extend(changed);
            s.before.dark.extend(off.clone());
            s.before.offer(memory.since, off);
        });
        let back = |l: &'_ Light| (l.write(true), l.gradient.is_some().then(|| l.write(false)));
        // Long after the film nothing is lit that is dark.
        let others = to_restore(&memory.others, &lights).into_iter().filter(|l| around != Around::Leave || lights.get(&l.id).is_some_and(|n| n.on));
        let mut result = self.write(others.map(|l| (l.id.as_str(), back(l).0, back(l).1)));
        if result.as_ref().is_err_and(passes) || around == Around::Leave || memory.area.is_empty() {
            return result;
        }
        let end = Instant::now() + Duration::from_secs(12);
        while memory.area.iter().any(|m| lights.get(&m.id).is_some_and(|l| l.streaming)) && Instant::now() < end && !self.is_overruled() {
            self.pause(Duration::from_millis(500));
            lights = self.read()?;
        }
        // Such a scene lights the whole room, so not when somebody has switched it off in the meantime.
        let lit = |id: &String| around == Around::All || lights.get(id).is_some_and(|n| n.on);
        let clocks: Vec<&(String, BTreeSet<String>)> = memory.clocks.iter().filter(|c| memory.area.iter().any(|l| c.1.contains(&l.id) && lit(&l.id))).collect();
        let stays = |l: &&Light| !clocks.iter().any(|c| c.1.contains(&l.id)) && match lights.get(&l.id) {
            Some(n) if around != Around::All && n.on != l.on => n.on && self.after.as_ref().is_none_or(|a| a.get(&l.id).is_some_and(|a| a.on)),
            _ => true,
        };
        // Twice, whatever the Bridge reports: a lamp may keep the last colour of the film while the Bridge already names the old one,
        // and the Bridge's own setting for the end of the film comes a moment later.
        for pause in [0, 2] {
            self.pause(Duration::from_secs(pause));
            result = self.write(memory.area.iter().filter(stays).map(|l| (l.id.as_str(), back(l).0, back(l).1)));
            if result.as_ref().is_err_and(passes) {
                return result;
            }
        }
        if clocks.is_empty() || self.is_overruled() {
            return result;
        }
        let home = self.shared.lock().unwrap().home.clone();
        let mut own: Vec<&Light> = vec![];
        for (id, lamps) in &clocks {
            result = result.and(self.client.put(&format!("/smart_scene/{id}"), &json!({"recall": {"action": "activate"}})));
            // The scene reaches the whole room, also lamps that were changed after it.
            let room = home.scenes.iter().find(|s| s.id == *id).and_then(|s| home.rooms.iter().find(|r| r.id == s.room));
            let changed = room.iter().flat_map(|r| &r.lights).filter(|id| !lamps.contains(*id));
            own.extend(changed.filter_map(|id| memory.area.iter().filter(stays).find(|l| l.id == *id).or(lights.get(id))));
        }
        result.and(self.write(own.iter().map(|l| (l.id.as_str(), back(l).0, back(l).1))))
    }
}

/// Whether a dark lamp still has in it what it showed then.
fn shows_still(now: &Light, then: &Light) -> bool {
    Light { on: true, ..now.clone() }.is_like(&Light { on: true, ..then.clone() })
}

/// Another try may help, if need be after pairing again.
fn passes(e: &Error) -> bool {
    matches!(e, Error::Offline(_) | Error::Busy | Error::NotPaired | Error::WrongCertificate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(id: &str, on: bool, brightness: Option<f64>) -> Light {
        Light { id: id.into(), on, brightness, ..Default::default() }
    }

    fn lamps(all: &[Light]) -> Lights {
        all.iter().map(|l| (l.id.clone(), l.clone())).collect()
    }

    fn room(id: &str, zone: bool, lights: &[&str]) -> Room {
        Room { id: id.into(), zone, lights: lights.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }

    fn home() -> Home {
        let area = Area { id: "AB".into(), name: "TV".into(), lights: ["tv".to_owned()].into() };
        Home { rooms: vec![room("living", false, &["tv", "sofa", "plug", "dark", "low"]), room("hall", false, &["hall"]), room("all", true, &["tv", "sofa", "hall"])], areas: vec![area], ..Default::default() }
    }

    #[test]
    fn a_film_dims_only_lamps_that_are_on_around_the_television() {
        let area = AreaName { id: "ab".into(), ..Default::default() };
        let now = lamps(&[lamp("tv", true, Some(80.0)), lamp("sofa", true, Some(80.0)), lamp("plug", true, None), lamp("dark", false, Some(80.0)), lamp("low", true, Some(9.0)), lamp("hall", true, Some(80.0))]);
        let home = home();
        let ids = |rooms: Option<&Vec<String>>| to_dim(&home, &now, &home.area(&area), &home.dimmed_rooms(&area, rooms), 20.0).iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(None), ["sofa"]);
        assert_eq!(ids(Some(&vec!["hall".into()])), ["hall"]);
        assert!(ids(Some(&vec![])).is_empty());
        assert!(home.area(&AreaName { id: "other".into(), name: "TV".into(), ..Default::default() }).contains("tv"), "the name helps when the number is another");
        assert!(home.area(&AreaName::default()).is_empty());
    }

    #[test]
    fn a_lamp_changed_during_the_film_stays_as_it_is() {
        let others: Vec<_> = ["same", "brighter", "off"].map(|id| (lamp(id, true, Some(80.0)), 20.0)).into();
        let now = lamps(&[lamp("same", true, Some(20.4)), lamp("brighter", true, Some(50.0)), lamp("off", false, Some(20.0))]);
        assert_eq!(to_restore(&others, &now).iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["same"]);
        let dark: Vec<_> = ["same", "off"].map(|id| (lamp(id, true, Some(80.0)), 0.0)).into();
        assert_eq!(to_restore(&dark, &now).iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["off"]);
    }

    /// The living room of `home` with a plug that is on and one lamp that is dark.
    fn evening() -> Shared {
        let lights = lamps(&[lamp("tv", true, Some(80.0)), lamp("sofa", true, Some(30.0)), lamp("plug", true, None), lamp("dark", false, Some(80.0)), lamp("low", true, Some(9.0)), lamp("hall", false, Some(50.0))]);
        Shared { phase: Phase::Ready, home: home(), lights, ..Default::default() }
    }

    fn lit(s: &Shared) -> Vec<&str> {
        s.lights.values().filter(|l| l.on).map(|l| l.id.as_str()).collect()
    }

    #[test]
    fn only_lamps_go_with_a_room() {
        let s = evening();
        let ids = |r: &Room| r.switched(&s.lights).iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&s.home.rooms[0]), ["dark", "low", "sofa", "tv"]);
        assert_eq!(ids(&room("fan", false, &["plug"])), ["plug"], "a room with nothing else can still be switched");
        let (on, brightness, _) = s.home.rooms[0].shows(&s.lights, &Before::default());
        assert_eq!((on, brightness), (true, 40));
    }

    /// Off and on again in the window: the lamps are shown as before, and the plug has nothing to do with it.
    #[test]
    fn a_room_is_shown_as_before() {
        let mut s = evening();
        s.home.rooms.iter_mut().for_each(|r| r.group = r.id.clone());
        let before = s.lights.clone();
        let set = |s: &mut Shared, want| s.ask(&Cmd::Set { target: Target::Room("living".into()), want, moving: false });
        set(&mut s, Want::on(false));
        assert_eq!(lit(&s), ["plug"]);
        let (on, brightness, _) = s.home.rooms[0].shows(&s.lights, &s.before);
        assert_eq!((on, brightness), (false, 40), "the dark card tells what comes back");
        set(&mut s, Want::on(true));
        assert_eq!(s.lights, before, "a lamp that was dark stays dark");
        // A brightness is meant for the lamps that were lit too.
        set(&mut s, Want::on(false));
        set(&mut s, Want { on: Some(true), brightness: Some(55), tone: None });
        assert_eq!(lit(&s), ["low", "plug", "sofa", "tv"]);
        assert!(["low", "sofa", "tv"].iter().all(|l| s.lights[*l].brightness == Some(55.0)));
        // Where nothing is known everything is lit.
        set(&mut s, Want::on(false));
        s.before = Before::default();
        set(&mut s, Want::on(true));
        assert_eq!(lit(&s), ["dark", "low", "plug", "sofa", "tv"]);
    }

    /// The notes of a room are gone as soon as somebody uses it, also in the time in which this app does not look. A zone reaches over several
    /// rooms: that lamps beside it stay lit, or that one of its rooms is dark already, says nothing.
    #[test]
    fn the_note_of_a_room_ends_when_it_is_used() {
        let mut s = evening();
        s.home.rooms.iter_mut().for_each(|r| r.group = r.id.clone());
        s.lights.insert("hall".into(), lamp("hall", false, Some(50.0)));
        s.home.rooms.push(room("kitchen", false, &["ceiling", "counter"]));
        s.home.rooms[2].lights.insert("ceiling".into());
        s.lights.extend(lamps(&[lamp("ceiling", true, Some(80.0)), lamp("counter", false, Some(80.0))]));
        let set = |s: &mut Shared, room: &str, on| s.ask(&Cmd::Set { target: Target::Room(room.into()), want: Want::on(on), moving: false });
        let read = |s: &mut Shared, old: &Lights| { let (home, now) = (s.home.clone(), s.lights.clone()); s.before.clear(&home, old, &now); now };
        let notes = |s: &Shared| s.before.dark.keys().cloned().collect::<Vec<_>>().join(" ");

        let old = s.lights.clone();
        set(&mut s, "kitchen", false);
        let old = read(&mut s, &old);
        set(&mut s, "all", false);
        assert_eq!(notes(&s), "ceiling sofa tv", "the kitchen was dark before");
        let old = read(&mut s, &old);
        assert_eq!(notes(&s), "ceiling sofa tv", "another lamp of the living room is still lit");
        set(&mut s, "all", true);
        assert!(!s.lights["hall"].on, "it was dark before");
        assert!(s.lights["ceiling"].on);
        read(&mut s, &old);
        assert_eq!(notes(&s), "");

        // Used by somebody else and dark again: seen by what the lamp shows in the dark.
        let old = s.lights.clone();
        set(&mut s, "living", false);
        let old = read(&mut s, &old);
        let old = read(&mut s, &old);
        assert_eq!(notes(&s), "low sofa tv");
        s.lights.get_mut("sofa").unwrap().brightness = Some(10.0);
        let old = read(&mut s, &old);
        assert_eq!(notes(&s), "");
        // The Sync Box still leads one of them, so it has not gone off.
        set(&mut s, "living", true);
        let old = read(&mut s, &old);
        set(&mut s, "living", false);
        s.lights.get_mut("tv").unwrap().on = true;
        let old = read(&mut s, &old);
        assert_eq!(notes(&s), "");
        // Lit by a switch on the wall.
        set(&mut s, "living", true);
        let old = read(&mut s, &old);
        set(&mut s, "living", false);
        let old = read(&mut s, &old);
        s.lights.get_mut("dark").unwrap().on = true;
        read(&mut s, &old);
        assert_eq!(notes(&s), "");
    }

    /// A room that a film has dimmed goes off in the middle of it: it comes back as it was before the film.
    #[test]
    fn a_dimmed_room_does_not_stay_dim() {
        let mut s = evening();
        s.home.rooms.iter_mut().for_each(|r| r.group = r.id.clone());
        s.memory = Some(Memory { others: vec![(lamp("sofa", true, Some(70.0)), 20.0)], area: vec![lamp("tv", true, Some(60.0))], ..Default::default() });
        s.lights.get_mut("sofa").unwrap().brightness = Some(20.0);
        s.ask(&Cmd::Set { target: Target::Lamp("sofa".into()), want: Want::on(false), moving: false });
        s.ask(&Cmd::Set { target: Target::Room("living".into()), want: Want::on(false), moving: false });
        s.memory = None;
        let (home, now) = (s.home.clone(), s.lights.clone());
        s.before.clear(&home, &now, &now);
        s.ask(&Cmd::Set { target: Target::Lamp("sofa".into()), want: Want::on(true), moving: false });
        assert_eq!(s.lights["sofa"].brightness, Some(70.0));
        s.ask(&Cmd::Set { target: Target::Lamp("tv".into()), want: Want::on(true), moving: false });
        assert_eq!(s.lights["tv"].brightness, Some(60.0));
        let now = s.lights.clone();
        s.before.clear(&home, &now, &now);
        assert!(s.before.changed.is_empty());
    }

    #[test]
    fn everything_off_is_remembered_with_its_time() {
        let mut s = evening();
        let before = s.lights.clone();
        s.ask(&Cmd::AllOff(Some(1000)));
        assert_eq!(lit(&s), ["plug"]);
        let (since, all) = s.before.all.clone().unwrap();
        assert_eq!((since, all.keys().map(String::as_str).collect::<Vec<_>>()), (1000, vec!["low", "sofa", "tv"]));
        s.ask(&Cmd::AllOff(None));
        assert_eq!(s.before.all.as_ref().map(|a| a.0), Some(1000), "what was in the evening is kept");
        s.ask(&Cmd::Again(since, all));
        assert_eq!((&s.lights, s.before.all.is_none()), (&before, true));
        // Nothing is lit: what is known from before stays. A lamp that the window did not know of is noted later.
        s.before.all = Some((1000, lamps(&[lamp("sofa", true, Some(30.0))])));
        s.lights.values_mut().for_each(|l| l.on = false);
        s.ask(&Cmd::AllOff(Some(2000)));
        assert_eq!(s.before.all.as_ref().map(|a| (a.0, a.1.len())), Some((1000, 1)));
        s.note(Some(2000), &before);
        assert_eq!(s.before.all.as_ref().map(|a| (a.0, a.1.len())), Some((2000, 3)));
        s.note(Some(2000), &before);
        assert!(s.before.dark.contains_key("tv") && !s.before.dark.contains_key("plug"));
        // What a Bridge last said that is gone by now does not count.
        s.lights = before.clone();
        s.gone = true;
        assert!(s.lit().is_empty());
        s.gone = false;
        // In the middle of a film that counts which was before it. What somebody has set during it counts as it is.
        let dim = |id: &str, was: f64| (lamp(id, true, Some(was)), 20.0);
        s.memory = Some(Memory { others: vec![dim("sofa", 70.0), dim("low", 90.0)], area: vec![lamp("tv", true, Some(60.0))], ..Default::default() });
        s.lights.get_mut("sofa").unwrap().brightness = Some(20.0);
        let level = |s: &Shared, id: &str| s.lit()[id].brightness;
        assert_eq!((level(&s, "sofa"), level(&s, "low"), level(&s, "tv")), (Some(70.0), Some(9.0), Some(60.0)));
        assert!(!s.went_dark());
        ["sofa", "low"].iter().for_each(|id| s.lights.get_mut(*id).unwrap().on = false);
        assert!(!s.went_dark(), "those around the television are still lit");
        s.lights.get_mut("tv").unwrap().on = false;
        assert!(s.went_dark(), "somebody has switched everything off");
        // Lamps that go off for the film are dark without anybody's doing.
        s.memory = Some(Memory { others: vec![(lamp("sofa", true, Some(70.0)), 0.0)], ..Default::default() });
        assert!(!s.went_dark());
    }

    #[test]
    fn a_lamp_comes_back_with_one_kind_of_colour() {
        let v = json!({"id": "a", "on": {"on": true}, "dimming": {"brightness": 40.5}, "color_temperature": {"mirek": 300, "mirek_valid": true},
            "color": {"xy": {"x": 0.4, "y": 0.4}}, "mode": "normal"});
        let l = Light::read(&v).unwrap();
        assert_eq!(l.write(true), json!({"on": {"on": true}, "dimming": {"brightness": 40.5}, "color_temperature": {"mirek": 300}}));
        let mut v = v;
        v["color_temperature"] = json!({"mirek": null, "mirek_valid": false});
        assert_eq!(Light::read(&v).unwrap().write(true)["color"], json!({"xy": {"x": 0.4, "y": 0.4}}));
        v["on"]["on"] = json!(false);
        assert_eq!(Light::read(&v).unwrap().write(true), json!({"on": {"on": false}}));
        assert_eq!(Light::read(&json!({"id": "a"})), None);
    }

    #[test]
    fn an_answer_that_gives_a_reason_is_not_an_empty_home() {
        let refused = |why: &str| Err(Error::Refused(why.into()));
        assert_eq!(rows(json!({"errors": [], "data": []})), Ok(vec![]));
        assert_eq!(rows(json!({"errors": [{"description": "busy"}], "data": []})), refused("busy"));
        assert_eq!(rows(json!({"errors": [{"description": "one is lost"}], "data": [1]})), Ok(vec![json!(1)]));
        assert_eq!(rows(json!({"errors": []})), refused("no data"));
    }

    #[test]
    fn a_lamp_without_a_room_is_not_forgotten() {
        let device = |n: u8| json!({"type": "device", "id": format!("d{n}"), "services": [{"rid": format!("l{n}"), "rtype": "light"}]});
        let light = |n: u8| json!({"type": "light", "id": format!("l{n}")});
        let group = |kind: &str, n: u8, children: Value| json!({"type": kind, "id": format!("r{n}"), "metadata": {"name": "R"}, "children": children, "services": [{"rid": format!("g{n}"), "rtype": "grouped_light"}]});
        let mut data = vec![device(1), device(2), device(3), light(1), light(2), light(3)];
        let loose = |data: &[Value]| Home::read(data).loose.into_iter().collect::<Vec<_>>();
        assert_eq!(loose(&data), ["l1", "l2", "l3"]);
        data.push(group("room", 1, json!([{"rid": "d1", "rtype": "device"}])));
        data.push(group("zone", 2, json!([{"rid": "l1", "rtype": "light"}, {"rid": "l2", "rtype": "light"}])));
        assert_eq!(loose(&data), ["l2", "l3"], "a zone is no room");
        data.push(group("room", 3, json!([{"rid": "d2", "rtype": "device"}, {"rid": "d3", "rtype": "device"}])));
        assert!(loose(&data).is_empty());
    }

    #[test]
    fn lamps_of_an_area_are_found_on_newer_bridges_too() {
        let data = [
            json!({"type": "entertainment_configuration", "id": "e", "metadata": {"name": "TV"}, "light_services": [], "channels": [{"members": [{"service": {"rid": "s1", "rtype": "entertainment"}}]}]}),
            json!({"type": "entertainment", "id": "s1", "renderer_reference": {"rid": "l1", "rtype": "light"}}),
            json!({"type": "entertainment", "id": "s2", "renderer_reference": {"rid": "l2", "rtype": "light"}}),
        ];
        assert_eq!(Home::read(&data).area(&AreaName { id: "e".into(), ..Default::default() }), ["l1".to_owned()].into());
    }

    #[test]
    fn scenes_for_strips_have_their_own_colour() {
        let scene = |x: f64| {
            let points: Vec<Value> = [x, x + 0.02].iter().map(|x| json!({"color": {"xy": {"x": x, "y": 0.3}}})).collect();
            let action = json!({"on": {"on": true}, "dimming": {"brightness": 80.0}, "gradient": {"points": points}});
            Scene::read(&json!({"type": "scene", "id": "s", "metadata": {"name": "S"}, "group": {"rid": "r"}, "actions": [{"target": {"rid": "strip"}, "action": action}]})).unwrap()
        };
        let (blue, red) = (scene(0.15), scene(0.65));
        assert!(blue.colour()[2] > blue.colour()[0] && red.colour()[0] > red.colour()[2], "{:?} {:?}", blue.colour(), red.colour());
        let mut lights: Lights = [("strip".to_owned(), Light { mirek: Some(366.0), xy: Some([0.45, 0.41]), ..lamp("strip", true, Some(80.0)) })].into();
        assert!(!blue.shown(&lights) && !red.shown(&lights), "a strip that is white shows neither");
        lights.get_mut("strip").unwrap().become_like(&blue.lights[0]);
        assert!(blue.shown(&lights) && !red.shown(&lights));
    }

    #[test]
    fn a_clock_scene_is_marked_as_long_as_it_runs() {
        let room = |id: &str, lamps: &[&str]| Room { id: id.into(), group: format!("g-{id}"), lights: lamps.iter().map(|l| l.to_string()).collect(), ..Default::default() };
        let clock = Scene { id: "c".into(), room: "living".into(), clock: true, running: true, ..Default::default() };
        let home = Home { rooms: vec![room("living", &["sofa"]), room("hall", &["hall"])], scenes: vec![clock], ..Default::default() };
        let shared = Shared { home, lights: ["sofa", "hall"].map(|n| (n.to_owned(), lamp(n, true, Some(50.0)))).into(), ..Default::default() };
        let after = |cmd: Cmd| {
            let mut s = shared.clone();
            s.ask(&cmd);
            s.home.scenes[0].shown(&s.lights)
        };
        let set = |target| Cmd::Set { target, want: Want::brightness(20), moving: false };
        assert!(after(set(Target::Room("g-hall".into()))), "another room");
        assert!(!after(set(Target::Room("g-living".into()))));
        assert!(!after(set(Target::Lamp("sofa".into()))));
        assert!(!after(Cmd::AllOff(None)));
    }

    #[test]
    #[ignore = "only reads, needs real Bridges: CONTROL_8K_BRIDGES=ADDRESS,ADDRESS cargo test real_bridges -- --ignored --nocapture"]
    fn real_bridges_say_who_they_are() {
        let Ok(hosts) = std::env::var("CONTROL_8K_BRIDGES") else { return };
        for host in hosts.split(',') {
            let first = Client::new(host, None, None);
            let about = first.about().unwrap();
            let pinned = Client::new(host, None, first.certificate());
            assert!(pinned.about().unwrap() == about && first.certificate().is_some_and(|c| c.len() == 64));
            let wrong = Client::new(host, None, Some("00".repeat(32)));
            assert!(matches!(wrong.about(), Err(Error::WrongCertificate)));
            println!("{} answers, its certificate is kept, another one refused", about.name);
        }
        let seen = crate::net::services(&["_hue._tcp"], Duration::from_secs(4), Duration::ZERO, false);
        println!("announced in the network: {:?}", seen.iter().map(|s| &s.name).collect::<Vec<_>>());
    }
}

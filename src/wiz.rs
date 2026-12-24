//! WiZ lamps. Each of them answers by itself in the home network, without a Bridge and without pairing: small JSON messages over UDP. One
//! thread switches all of them, and to the rest of the app it looks like one more Bridge whose lamps are in no room.

use std::net::{Ipv4Addr, UdpSocket};

use super::*;
use crate::net::{at, router_name};

/// What stands in the place of the number of a Bridge.
pub const ID: &str = "wiz";
const PORT: u16 = 38899;

/// When a question is asked once more, as datagrams get lost (milliseconds after the one before), and how long the last one has.
const TRIES: [u64; 4] = [400, 800, 1500, 1300];
/// The same when it is only looked at: a lamp that has answered last time, and one that has not.
const LOOK: [u64; 3] = [400, 800, 1500];
const ONCE: [u64; 1] = [500];

/// A lamp as it is kept in the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    /// Its MAC. The address may change.
    pub id: String,
    pub host: String,
    pub name: String,
    /// It goes off during a film.
    pub film: bool,
    pub colours: bool,
    /// The white tones it knows, in kelvin.
    pub whites: Option<(u32, u32)>,
    /// Its lowest brightness, in percent.
    pub low: u32,
}

/// Asks a lamp until it answers. A refusal is an answer, too.
fn ask(host: &str, method: &str, params: Value, tries: &[u64]) -> Result<Value, Error> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.connect(at(host, PORT, 0))?;
    let question = json!({"method": method, "params": params}).to_string();
    let mut buf = [0; 2048];
    for wait in tries {
        let _ = socket.send(question.as_bytes());
        let end = Instant::now() + Duration::from_millis(*wait);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            let n = match socket.recv(&mut buf) {
                Ok(n) => n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => continue,
                Err(_) => {
                    std::thread::sleep(left); // nobody is at this port: perhaps the lamp is just starting
                    break;
                }
            };
            let Ok(mut answer) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
            if answer["method"] == method {
                return match answer["error"]["message"].as_str() {
                    Some(why) => Err(Error::Refused(why.into())),
                    None => Ok(answer["result"].take()),
                };
            }
        }
    }
    Err(Error::Offline(host.into()))
}

/// How a lamp is called that the router has no name for.
pub fn plain_name(id: &str) -> String {
    format!("WiZ {}", id.get(8..).unwrap_or(id).to_uppercase())
}

/// The lamp at this address, if there is one. Two short questions are enough to find out: most addresses belong to nobody.
pub fn found(host: &str) -> Option<Lamp> {
    let pilot = ask(host, "getPilot", json!({}), &[350, 650]).ok()?;
    let id = pilot["mac"].as_str().filter(|m| m.len() == 12 && m.chars().all(|c| c.is_ascii_hexdigit()))?.to_lowercase();
    let module = ask(host, "getSystemConfig", json!({}), &TRIES).ok()?["moduleName"].as_str().unwrap_or_default().to_uppercase();
    if module.contains("SOCKET") || pilot["dimming"].is_null() && pilot["temp"].is_null() && pilot["sceneId"].is_null() {
        return None; // a plug, not a lamp
    }
    let model = ask(host, "getModelConfig", json!({}), &TRIES[..2]).unwrap_or_default();
    let range: Vec<u32> = model["cctRange"].as_array().into_iter().flatten().filter_map(|k| Some(k.as_u64()? as u32)).collect();
    let (colours, whites) = (module.contains("RGB"), !module.contains("SHDW"));
    let range = range.iter().min().copied().zip(range.iter().max().copied()).filter(|r| r.0 < r.1).unwrap_or(if colours { (2200, 6500) } else { (2700, 6500) });
    let name = host.parse::<Ipv4Addr>().ok().and_then(router_name).unwrap_or_else(|| plain_name(&id));
    let low = model["minDimLevel"].as_u64().map_or(10, |l| (l as u32).clamp(1, 10));
    Some(Lamp { id, host: host.into(), name, film: true, colours, whites: whites.then_some(range), low })
}

impl Lamp {
    /// What it says of itself, in the words of the app. `None`: another lamp has its address by now.
    fn read(&self, pilot: &Value) -> Option<Light> {
        if !pilot["mac"].as_str()?.eq_ignore_ascii_case(&self.id) {
            return None;
        }
        let number = |name: &str| pilot[name].as_f64();
        let scene = number("sceneId").filter(|s| *s > 0.0);
        // Only what belongs together: colour, white tone and scene exclude each other, and it refuses a scene 0.
        let words: &[&str] = if scene.is_some() { &["sceneId", "speed", "dimming"] } else if number("temp").is_some() { &["temp", "dimming"] } else { &["r", "g", "b", "c", "w", "dimming"] };
        let colour = [number("r"), number("g"), number("b")].map(|c| c.map(|c| c + number("w").unwrap_or(0.0).max(number("c").unwrap_or(0.0))));
        Some(Light {
            id: self.id.clone(),
            name: self.name.clone(),
            on: pilot["state"].as_bool()?,
            brightness: Some(number("dimming").unwrap_or(100.0)),
            mirek: number("temp").filter(|t| scene.is_none() && *t > 0.0).map(|t| 1e6 / t),
            xy: if let ([Some(r), Some(g), Some(b)], None) = (colour, scene) {
                let (hue, full) = colour::from_rgb([r, g, b]);
                Some(colour::to_xy(hue, full))
            } else {
                None
            },
            pilot: Some(words.iter().filter_map(|w| Some(((*w).to_owned(), pilot.get(w)?.clone()))).collect::<serde_json::Map<_, _>>().into()),
            ..self.unknown()
        })
    }

    /// The lamp as long as it says nothing.
    fn unknown(&self) -> Light {
        let mirek = |kelvin: u32| 1_000_000 / kelvin.max(1);
        Light { id: self.id.clone(), name: self.name.clone(), brightness: Some(100.0), colours: self.colours, whites: self.whites.map(|(warm, cold)| (mirek(cold), mirek(warm))), silent: true, ..Default::default() }
    }

    /// What has to be said to a lamp that is lit, or is being switched on, so that it shows this.
    fn values(&self, want: &Want) -> serde_json::Map<String, Value> {
        let mut say = serde_json::Map::new();
        if let Some(b) = want.brightness {
            say.insert("dimming".into(), b.clamp(self.low, 100).into());
        }
        match (want.tone, self.whites) {
            (Some(Tone::White(mirek)), Some((warm, cold))) => {
                say.insert("temp".into(), (1_000_000 / mirek.max(1)).clamp(warm, cold).into());
            }
            (Some(Tone::Colour(hue, full)), _) if self.colours => {
                let [r, g, b] = colour::to_rgb(hue, full);
                say.extend([("r", r), ("g", g), ("b", b), ("c", 0), ("w", 0)].map(|(k, v)| (k.to_owned(), v.into())));
            }
            _ => {}
        }
        say
    }

    fn look(&self, tries: &[u64]) -> Result<Light, Error> {
        let pilot = ask(&self.host, "getPilot", json!({}), tries)?;
        self.read(&pilot).map(|l| Light { silent: false, ..l }).ok_or_else(|| Error::Offline(self.host.clone()))
    }

    fn say(&self, words: serde_json::Map<String, Value>) -> Result<(), Error> {
        ask(&self.host, "setPilot", words.into(), &TRIES).map(drop)
    }

    fn off(&self) -> Result<(), Error> {
        self.say([("state".to_owned(), false.into())].into_iter().collect())
    }

    /// Switches it on as it was. It keeps that by itself while it is off, so it is told only when it is something else by now.
    fn on(&self, now: &Light, before: Option<&Light>, want: &Want) -> Result<(), Error> {
        let mut words = serde_json::Map::from_iter([("state".to_owned(), Value::Bool(true))]);
        if let Some(Value::Object(before)) = before.and_then(|b| b.pilot.as_ref()).filter(|b| now.pilot.as_ref() != Some(b)) {
            words.extend(before.clone());
        }
        let new = self.values(want);
        if want.tone.is_some() {
            words.retain(|w, _| w == "state" || w == "dimming");
        }
        words.extend(new);
        self.say(words)
    }
}

/// `lamps`: those in the settings.
pub fn start(lamps: Vec<Lamp>, repaint: impl Fn() + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let handle = Handle { id: ID.into(), tx, shared: shared.clone() };
    std::thread::spawn(move || {
        let files = Files::open(ID, shared.clone());
        let inbox = Inbox { rx, queue: VecDeque::new(), shared: shared.clone() };
        let mut w = Worker { inbox, files: Mutex::new(files), shared, repaint: Box::new(repaint), lamps: vec![], watched: Eyes::Away, open: None, went: vec![] };
        w.know(lamps);
        w.run();
    });
    handle
}

struct Worker {
    inbox: Inbox,
    /// Locked before `shared`, never after it.
    files: Mutex<Files>,
    shared: Arc<Mutex<Shared>>,
    repaint: Box<dyn Fn() + Send>,
    lamps: Vec<Lamp>,
    watched: Eyes,
    /// Lamps that shall come back after a film and do not answer, and since when: by the clock on the wall, the computer may sleep.
    open: Option<u64>,
    /// Lamps that somebody else has switched off, when that was seen, and what they showed before.
    went: Vec<(u64, Light)>,
}

impl Worker {
    fn change(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.shared.lock().unwrap());
        (self.repaint)();
    }

    fn know(&mut self, lamps: Vec<Lamp>) {
        self.change(|s| {
            s.home.loose = lamps.iter().map(|l| l.id.clone()).collect();
            s.lights.retain(|id, _| lamps.iter().any(|l| l.id == *id));
            for l in &lamps {
                let shown = s.lights.entry(l.id.clone()).or_insert_with(|| l.unknown());
                shown.name = l.name.clone();
            }
        });
        self.lamps = lamps;
    }

    fn run(mut self) {
        loop {
            let open = self.open.is_some();
            if !self.inbox.sleep(|| open) {
                return;
            }
            self.read();
            if self.open.is_some() {
                self.bring_back();
            }
            self.files.lock().unwrap().keep_before();

            let pause = match self.watched {
                _ if self.open.is_some() => Duration::from_secs(1),
                Eyes::Lights => Duration::from_secs(2),
                Eyes::Theme => Duration::from_secs(4),
                // Another app may switch them off for a film, and during it somebody may light one of those that wait for its end.
                Eyes::Away => Duration::from_secs(5),
            };
            let mut next = self.inbox.next(pause);
            loop {
                match next {
                    Ok(Cmd::End) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(cmd) => self.handle(cmd),
                    Err(RecvTimeoutError::Timeout) => break,
                }
                next = self.inbox.next(Duration::from_millis(300)); // several commands often come together
            }
        }
    }

    /// Does the same with several lamps at once: one that does not answer keeps nobody waiting but the thread.
    fn each<T: Send>(&self, which: impl Fn(&Lamp) -> bool, what: impl Fn(&Lamp) -> T + Sync) -> Vec<T> {
        std::thread::scope(|s| {
            let all: Vec<_> = self.lamps.iter().filter(|l| which(l)).map(|l| { let what = &what; s.spawn(move || what(l)) }).collect();
            all.into_iter().filter_map(|t| t.join().ok()).collect()
        })
    }

    fn read(&mut self) {
        let (moves, silent) = {
            let s = self.shared.lock().unwrap();
            (s.moves, s.lights.values().filter(|l| l.silent).map(|l| l.id.clone()).collect::<BTreeSet<_>>())
        };
        let seen = self.each(|_| true, |l| (l.id.clone(), l.look(if silent.contains(&l.id) { &ONCE } else { &LOOK })));
        let lit: BTreeSet<String> = seen.iter().filter(|(_, l)| l.as_ref().is_ok_and(|l| l.on)).map(|(id, _)| id.clone()).collect();
        let time = super::now();
        let mut went = std::mem::take(&mut self.went);
        went.retain(|(t, _)| time.saturating_sub(*t) < 10);
        self.change(|s| {
            if s.moves != moves {
                return; // that was in another network
            }
            let one = seen.iter().any(|(_, l)| l.is_ok());
            (s.phase, s.gone) = if one { (Phase::Ready, false) } else { (Phase::Failed(Error::Offline(String::new())), true) };
            s.read_at = time;
            if s.waiting == 0 {
                went.extend(seen.iter().filter(|(_, l)| l.as_ref().is_ok_and(|l| !l.on)).filter_map(|(id, _)| s.lights.get(id)).filter(|l| l.on).map(|l| (time, l.clone())));
                for (id, l) in seen {
                    match l {
                        Ok(l) => drop(s.lights.insert(id, l)),
                        Err(_) => s.lights.values_mut().filter(|l| l.id == id).for_each(|l| (l.on, l.silent) = (false, true)),
                    }
                }
                let Shared { before, home, lights, .. } = &mut *s;
                before.clear(home, &Lights::new(), lights);
            }
        });
        self.went = went;
        // Somebody has lit one of them during the film: it is not for the app to switch it any more.
        self.forget(|id| lit.contains(id));
    }

    /// Changes what is remembered of the lamps during a film.
    fn forget(&self, ids: impl Fn(&str) -> bool) {
        let files = self.files.lock().unwrap();
        let memory = self.shared.lock().unwrap().memory.clone();
        if let Some(mut m) = memory.filter(|m| m.others.iter().any(|(l, _)| ids(&l.id))) {
            m.others.retain(|(l, _)| !ids(&l.id));
            files.keep(Some(&m));
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        self.files.lock().unwrap().keep_before(); // before the first lamp changes
        let (results, waited) = match cmd {
            Cmd::Set { target: Target::Lamp(id), want, .. } => {
                self.forget(|l| l == id && want.on.is_some());
                let results = self.each(|l| l.id == id, |l| {
                    let now = l.look(&TRIES)?;
                    match want.on {
                        Some(true) if !now.on => l.on(&now, None, &want),
                        Some(false) => l.off(),
                        // A brightness or a colour would light it.
                        _ if now.on && !l.values(&want).is_empty() => l.say(l.values(&want)),
                        _ => Ok(()),
                    }
                });
                (results, true)
            }
            Cmd::AllOff(since) => {
                self.open = None;
                self.forget(|_| true);
                let (files, shared) = (&self.files, &self.shared);
                (self.each(|_| true, |l| {
                    let now = l.look(&TRIES)?;
                    if !now.on {
                        return Ok(());
                    }
                    let mut files = files.lock().unwrap();
                    shared.lock().unwrap().note(since, &[(l.id.clone(), now)].into());
                    files.keep_before();
                    drop(files);
                    l.off()
                }), true)
            }
            Cmd::Again(since, lamps) => {
                self.change(|s| s.used_up(since));
                self.forget(|id| lamps.contains_key(id));
                let done = self.each(|l| lamps.contains_key(&l.id), |l| {
                    let result = l.look(&TRIES).and_then(|now| {
                        if now.on && now.pilot == lamps[&l.id].pilot { Ok(()) } else { l.on(&now, lamps.get(&l.id), &Want::default()) }
                    });
                    (l.id.clone(), result)
                });
                // Those that could not be reached can be tried again.
                let left: Lights = done.iter().filter(|(_, r)| matches!(r, Err(Error::Offline(_)))).filter_map(|(id, _)| lamps.get_key_value(id)).map(|(id, l)| (id.clone(), l.clone())).collect();
                if !left.is_empty() {
                    self.change(|s| s.before.all = s.before.all.take().or(Some((since, left))));
                }
                (done.into_iter().map(|(_, r)| r).collect(), true)
            }
            Cmd::Set { .. } | Cmd::Scene(_) => (vec![], true),
            Cmd::Lamps(lamps) => return self.know(lamps),
            Cmd::Watch(eyes) => return self.watched = eyes,
            // Nobody waits for lamps that only go off: what they show is read when they do.
            Cmd::Remember(_, done) => {
                let _ = done.send(());
                return;
            }
            Cmd::Dim { .. } => return self.film_starts(),
            Cmd::Restore(around) => return self.film_ends(around),
            Cmd::Anew(_) | Cmd::AtOnce | Cmd::Paired(_) | Cmd::Look | Cmd::End => return,
        };
        self.files.lock().unwrap().keep_before();
        self.tell_refused(&results);
        self.change(|s| s.waiting = s.waiting.saturating_sub(u32::from(waited)));
    }

    /// A lamp without power says enough by its silence.
    fn tell_refused(&self, results: &[Result<(), Error>]) {
        self.change(|s| s.refused = results.iter().any(|r| matches!(r, Err(Error::Refused(_)))));
    }

    /// The chosen lamps that are lit go off. What each of them showed is on the disk before that.
    fn film_starts(&mut self) {
        self.open = None;
        let (files, shared, time) = (&self.files, &self.shared, super::now());
        let went = |id: &str| self.went.iter().find(|(t, l)| l.id == id && time.saturating_sub(*t) < 10).map(|(_, l)| l.clone());
        let results = self.each(|l| l.film, |l| -> Result<(), Error> {
            let now = l.look(&TRIES)?;
            let dark = !now.on;
            {
                let files = files.lock().unwrap();
                let (memory, seen) = { let s = shared.lock().unwrap(); (s.memory.clone(), s.lights.get(&l.id).filter(|_| !s.is_old()).cloned()) };
                let mut m = memory.unwrap_or_else(|| Memory { since: super::now(), ..Default::default() });
                let before = if !dark {
                    now
                } else if m.others.iter().any(|(o, _)| o.id == l.id) {
                    return Ok(()); // it still waits for the end of the film before
                } else if let Some(l) = seen.filter(|l| l.on).or_else(|| went(&l.id)) {
                    l // the app on another device was faster, and perhaps it is closed when the film ends
                } else {
                    return Ok(()); // it stays off
                };
                m.others.retain(|(o, _)| o.id != l.id);
                m.others.push((before, 0.0));
                files.keep(Some(&m));
            }
            if !dark {
                l.off()?;
            }
            shared.lock().unwrap().lights.values_mut().filter(|o| o.id == l.id).for_each(|o| o.on = false);
            Ok(())
        });
        self.tell_refused(&results);
    }

    /// Those that the app has switched off come back. Too long after the film nothing is lit by itself, but offered.
    fn film_ends(&mut self, around: Around) {
        if around == Around::Leave {
            self.offer();
        } else if self.shared.lock().unwrap().remembers() {
            self.open = Some(super::now());
            self.bring_back();
        }
        self.change(|s| s.restoring = false);
    }

    /// The lamps stay dark. What they showed before the film is there for the large key, and for their cards.
    fn offer(&mut self) {
        self.open = None;
        let files = self.files.lock().unwrap();
        let mut s = self.shared.lock().unwrap();
        if let Some(m) = s.memory.take() {
            s.before.offer(m.since, m.others.into_iter().map(|(l, _)| (l.id.clone(), l)).collect());
        }
        drop(s);
        files.keep(None);
    }

    /// Lights what still is as the app has left it. A lamp that does not answer gets some more time: as soon as it does, it is its turn. Until
    /// then nobody waits for it.
    fn bring_back(&mut self) {
        if self.open.is_none_or(|t| super::now().saturating_sub(t) > LATE) {
            return self.offer();
        }
        let (others, silent) = {
            let s = self.shared.lock().unwrap();
            (s.memory.clone().unwrap_or_default().others, s.lights.values().filter(|l| l.silent).map(|l| l.id.clone()).collect::<BTreeSet<_>>())
        };
        let kept = |id: &str| others.iter().find(|(l, _)| l.id == id).map(|(l, _)| l);
        let results = self.each(|l| kept(&l.id).is_some() && !silent.contains(&l.id), |l| {
            let result = l.look(&TRIES).and_then(|now| if now.on { Ok(()) } else { l.on(&now, kept(&l.id), &Want::default()) });
            (l.id.clone(), result)
        });
        let done: Vec<&String> = results.iter().filter(|(_, r)| !matches!(r, Err(Error::Offline(_)))).map(|(id, _)| id).collect();
        self.forget(|id| done.iter().any(|d| *d == id) || !self.lamps.iter().any(|l| l.id == id));
        if results.iter().any(|(_, r)| matches!(r, Err(Error::Refused(_)))) {
            self.change(|s| s.refused = true);
        }
        if !self.shared.lock().unwrap().remembers() {
            self.open = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp() -> Lamp {
        Lamp { id: "aa0000000001".into(), host: "127.0.0.1:9".into(), name: "Shelf".into(), film: true, colours: true, whites: Some((2200, 6500)), low: 10 }
    }

    #[test]
    fn a_lamp_is_read_as_it_speaks() {
        let l = lamp();
        let read = |mut v: Value| {
            v["mac"] = json!("AA0000000001");
            l.read(&v).unwrap()
        };
        let scene = read(json!({"rssi": -50, "state": true, "sceneId": 11, "speed": 100, "dimming": 30}));
        assert!(scene.on && scene.brightness == Some(30.0) && scene.tone().is_none());
        assert_eq!(scene.pilot, Some(json!({"sceneId": 11, "speed": 100, "dimming": 30})));
        let white = read(json!({"state": false, "sceneId": 0, "temp": 2700, "dimming": 80}));
        assert!(!white.on && white.tone() == Some(Tone::White(370)));
        assert_eq!(white.pilot, Some(json!({"temp": 2700, "dimming": 80})), "never a scene 0: the lamp refuses it");
        let red = read(json!({"state": true, "sceneId": 0, "r": 255, "g": 0, "b": 0, "c": 0, "w": 0, "dimming": 84}));
        assert!(matches!(red.tone(), Some(Tone::Colour(hue, full)) if hue.min(1.0 - hue) < 0.02 && full > 0.95), "{:?}", red.tone());
        assert_eq!(l.read(&json!({"mac": "aa0000000002", "state": true, "dimming": 80})), None, "another lamp has its address");
        assert_eq!((l.read(&json!({"mac": "aa0000000001"})), l.read(&json!({}))), (None, None));
    }

    /// Only asks, and switches nothing: CONTROL_8K_REAL_WIZ=192.168.x.y cargo test real_lamp -- --ignored --nocapture
    #[test]
    #[ignore = "needs a real lamp"]
    fn real_lamp_says_what_it_is() {
        let host = std::env::var("CONTROL_8K_REAL_WIZ").expect("its address");
        let lamp = found(&host).expect("a lamp is there");
        println!("{lamp:?}\n{:?}", lamp.look(&TRIES).unwrap());
    }

    #[test]
    fn a_lamp_is_told_only_what_it_can_do() {
        let say = |l: &Lamp, want: Want| Value::Object(l.values(&want));
        assert_eq!(say(&lamp(), Want::brightness(3)), json!({"dimming": 10}));
        assert_eq!(say(&Lamp { low: 1, ..lamp() }, Want::brightness(3)), json!({"dimming": 3}));
        assert_eq!(say(&lamp(), Want::tone(Tone::White(500))), json!({"temp": 2200}));
        assert_eq!(say(&lamp(), Want::tone(Tone::Colour(0.0, 1.0))), json!({"r": 255, "g": 0, "b": 0, "c": 0, "w": 0}));
        assert_eq!(say(&Lamp { colours: false, ..lamp() }, Want::tone(Tone::Colour(0.0, 1.0))), json!({}));
        assert_eq!(say(&lamp(), Want::on(true)), json!({}));
    }
}

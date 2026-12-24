//! The whole cinema against made-up devices (tools/mock_*.py), which speak the real protocols on 127.0.0.1.
//! They need python3, uv and openssl, and a folder and ports of their own each: tools/test_cinema.sh starts them all at once.

use std::fs::File;
use std::path::PathBuf;
use std::process::{Child, Command};

use serde_json::Value;

use super::*;
use crate::bridge::{About, Target, Tone, Want};
use crate::worker::Phase;

fn ways(all: &[(&str, &str)]) -> BTreeMap<Ipv4Addr, Option<Ipv4Addr>> {
    all.iter().map(|(to, own)| (to.parse().unwrap(), own.parse().ok())).collect()
}

/// The own address tells where this device is, but only as long as no paired device answers.
#[test]
fn another_network_is_noticed() {
    let (start, box_, bridge) = (Instant::now(), "10.9.1.2", "10.9.1.3");
    let at = |s: u64| start + Duration::from_secs(s);
    let home = ways(&[(box_, "10.9.1.77"), (bridge, "10.9.1.77")]);
    let guest = ways(&[(box_, "10.66.0.9"), (bridge, "10.66.0.9")]);
    let none = ways(&[(box_, "-"), (bridge, "-")]);

    // At home nothing is said, whether somebody answers or not.
    let mut w = Whereabouts::new();
    assert_eq!((w.go(&home, at(0)), w.hear(false, false, at(0)), w.far()), (None, Net::Home, false));
    assert_eq!((w.go(&home, at(100)), w.hear(false, false, at(100)), w.far()), (None, Net::Home, false));
    // The Wi-Fi for guests: connected anew at once, and said after a moment.
    assert_eq!((w.go(&guest, at(101)), w.hear(false, false, at(101)), w.far()), (Some(Moved::Elsewhere), Net::Home, true));
    assert_eq!((w.go(&guest, at(104)), w.hear(false, false, at(104))), (None, Net::Home));
    assert_eq!((w.go(&guest, at(105)), w.hear(false, false, at(105)), w.far()), (None, Net::Elsewhere, true));
    // Home again: nothing is said any more in the same moment.
    assert_eq!((w.go(&home, at(200)), w.hear(false, false, at(200)), w.far()), (Some(Moved::Elsewhere), Net::Home, false));

    // Without a network. Back in the same one everything is connected anew too.
    assert_eq!((w.go(&none, at(300)), w.hear(true, false, at(300)), w.far()), (None, Net::Home, true), "what answered before counts no more");
    assert_eq!((w.go(&none, at(304)), w.hear(true, false, at(304))), (None, Net::Nowhere));
    assert_eq!((w.go(&home, at(310)), w.hear(false, false, at(310)), w.far()), (Some(Moved::Within), Net::Home, false));
    // A phone that wakes up elsewhere: also after a moment without a network the address from before counts.
    w.go(&none, at(320));
    assert_eq!(w.go(&guest, at(321)), Some(Moved::Elsewhere));
    assert_eq!(w.hear(false, false, at(324)), Net::Home, "the time begins with the address");
    assert_eq!(w.hear(false, false, at(325)), Net::Elsewhere);

    // And so it does when the system refuses to say anything in between.
    w.go(&home, at(330));
    assert_eq!((w.go(&ways(&[]), at(331)), w.hear(false, false, at(331)), w.far()), (None, Net::Home, false));
    assert_eq!(w.go(&guest, at(332)), Some(Moved::Elsewhere));

    // Two networks that know each other: whoever answers once is within reach.
    w.go(&home, at(400));
    w.go(&guest, at(401));
    assert_eq!((w.hear(true, false, at(402)), w.far()), (Net::Home, false));
    assert_eq!((w.go(&guest, at(500)), w.hear(false, false, at(500)), w.far()), (None, Net::Home, false), "also when they are silent later");

    // Another address in the same network, for example over a cable instead of the Wi-Fi.
    w.go(&home, at(600));
    assert_eq!(w.go(&ways(&[(box_, "10.9.1.78"), (bridge, "10.9.1.78")]), at(601)), Some(Moved::Within));
    assert!(!w.far());
    // One device in the own network is enough, and so is nothing at all to compare with.
    let mut w = Whereabouts::new();
    w.go(&ways(&[(box_, "10.66.0.9"), ("10.66.0.3", "10.66.0.9")]), at(0));
    assert_eq!((w.hear(false, false, at(100)), w.far()), (Net::Home, false));
    w.go(&ways(&[]), at(101));
    assert_eq!((w.hear(false, false, at(200)), w.far()), (Net::Home, false));
}

/// A new router gives the devices at home other addresses. They still announce themselves, so they are looked for first.
#[test]
fn a_new_router_is_no_other_network() {
    let start = Instant::now();
    let at = |s: u64| start + Duration::from_secs(s);
    let new = ways(&[("10.9.1.2", "10.8.0.5")]);
    let mut w = Whereabouts::new();
    assert_eq!(w.go(&new, at(0)), Some(Moved::Theirs), "the app has just been started");
    assert_eq!((w.hear(false, true, at(3)), w.hear(false, false, at(20)), w.far()), (Net::Home, Net::Home, true));
    assert_eq!(w.hear(false, false, at(30)), Net::Elsewhere, "not found all the same");
    let found = ways(&[("10.8.0.2", "10.8.0.5")]);
    assert_eq!((w.go(&found, at(31)), w.hear(false, false, at(31)), w.far()), (None, Net::Home, false));

    let mut home = config::Home::default();
    home.bridges.push(bridge::Paired { id: A.into(), name: "Bridge A".into(), host: "10.9.1.3".into(), key: "k".into(), cert_sha256: None });
    home.devices.push(Device::new(Role::Tv, Kind::AndroidTv, "10.9.1.4", "TV"));
    let says = |kind: &str, name: &str| names(&home, &Service { ip: Ipv4Addr::new(10, 8, 0, 3), kind: kind.into(), name: name.into() });
    assert!(says("_hue._tcp", "Hue Bridge - 000001") && says("_androidtvremote2._tcp", "TV"));
    assert!(!says("_hue._tcp", "Hue Bridge - 1A2B3C") && !says("_androidtvremote2._tcp", "TV of a friend") && !says("_slactrl._tcp", "AMP"));
}

/// Only what a device itself says is an answer: in another network somebody else may have its address.
#[test]
fn a_stranger_is_no_answer() {
    use crate::bridge::Phase as B;
    assert!([Phase::Ready, Phase::Forgotten, Phase::Failed(Error::Busy), Phase::Failed(Error::Refused(String::new()))].iter().all(Phase::is_answer));
    assert!([Phase::Connecting, Phase::NotPaired, Phase::Failed(Error::Offline(String::new())), Phase::Failed(Error::WrongCertificate)].iter().all(|p| !p.is_answer()));
    assert!([B::Ready, B::Failed(Error::NotPaired), B::Failed(Error::Busy)].iter().all(B::is_answer));
    assert!([B::Connecting, B::Failed(Error::Offline(String::new())), B::Failed(Error::WrongCertificate)].iter().all(|p| !p.is_answer()));
    let other = B::Failed(Error::WrongCertificate);
    assert!(other.is_forgotten(false) && !other.is_forgotten(true) && B::Failed(Error::NotPaired).is_forgotten(true));
    assert_eq!(net::own_address(Ipv4Addr::LOCALHOST).unwrap(), Some(Ipv4Addr::LOCALHOST));
}

/// A made-up device that ends with the test.
struct Mock {
    child: Child,
    log: PathBuf,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.signal("CONT");
        self.signal("TERM");
        let _ = self.child.wait();
    }
}

impl Mock {
    fn start(folder: &std::path::Path, program: &str, script: &str, args: &[&str]) -> Self {
        let log = folder.join(format!("{script}.{}.log", args[0].trim_start_matches('-')));
        // Its Python with all it needs, looked up once for all parts.
        let ready = std::env::var("CONTROL_8K_TV_PYTHON").ok().filter(|_| program == "uv");
        let mut command = Command::new(ready.as_deref().unwrap_or(program));
        if program == "uv" && ready.is_none() {
            command.args(["run", "--script"]);
        }
        let child = command.arg(format!("tools/{script}")).args(args).stdout(File::create(&log).unwrap()).spawn().unwrap();
        let mock = Self { child, log };
        until("a made-up device is ready", 40, || std::fs::read_to_string(&mock.log).unwrap().starts_with("ready\n"));
        mock
    }

    fn signal(&self, name: &str) {
        let _ = Command::new("kill").args(["-s", name, &self.child.id().to_string()]).status();
    }

    /// The device does not answer while this is done.
    fn silent<T>(&self, what: impl FnOnce() -> T) -> T {
        self.signal("STOP");
        let result = what();
        self.signal("CONT");
        result
    }

    fn lines(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// The device writes into the same kind of clock, so only its own order counts.
    fn has(&self, wanted: impl Fn(&Value) -> bool) -> usize {
        self.lines().iter().filter(|l| wanted(l)).count()
    }
}

fn until(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

type Lamps = BTreeMap<String, (bool, Option<i64>, Option<i64>, String)>;

/// The lamps as the made-up Bridge knows them: name, on, brightness, mirek, colours.
fn lamps(port: u16) -> Lamps {
    let https = crate::net::Https::new(&format!("127.0.0.1:{port}"), None);
    let all: Vec<Value> = serde_json::from_str(&https.call("GET", "/_test/state", None, None).unwrap()).unwrap();
    all.iter().map(|l| (l["name"].as_str().unwrap().into(), (l["on"] == true, l["brightness"].as_f64().map(|b| b.round() as i64), l["mirek"].as_i64(), format!("{} {}", l["xy"], l["gradient"])))).collect()
}

fn tell(port: u16, path: &str, body: Value) {
    crate::net::Https::new(&format!("127.0.0.1:{port}"), None).call("POST", path, None, Some(&body)).unwrap();
}

/// What has to be done about this address or number; `None` when it is not listed, for example because it is paired.
fn need(cinema: &Cinema, id: &str) -> Option<Need> {
    cinema.shared().open.iter().find(|o| o.what.id() == id).map(|o| o.state)
}

const A: &str = "001788FFFE000001";
const B: &str = "001788FFFE000002";

fn wait(seconds: f32) {
    std::thread::sleep(Duration::from_secs_f32(seconds));
}

/// The lamps of the area; together with the shelf lamp they are the living room.
const AREA: [&str; 4] = ["TV strip", "Left bar", "Right bar", "Floor lamp"];

/// All devices, paired with the app and switched off.
struct Stage {
    folder: PathBuf,
    a: Mock,
    b: Mock,
    tv_: Mock,
    av: Mock,
    ports: [u16; 7],
    worker: worker::Handle,
    cinema: Cinema,
}

fn host(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

impl Stage {
    /// Only the Sync Box takes part, and it is awake.
    fn quick(self) -> Self {
        self.cinema.edit(|h| h.devices.iter_mut().for_each(|d| d.takes_part = false));
        self.box_is(json!({"hdmiActive": true}));
        until("the box is awake", 10, || self.worker.shared().status.as_ref().unwrap().execution.mode == "passthrough");
        wait(2.0);
        self
    }

    fn lamps(&self) -> Lamps {
        lamps(self.ports[0])
    }

    fn lamp(&self, change: Value) {
        tell(self.ports[0], "/_test/light", change);
    }

    /// Something happens at the box without the app.
    fn box_is(&self, change: Value) {
        tell(self.ports[6], "/_test/box", change);
    }

    fn sync(&self) -> bool {
        self.worker.shared().status.as_ref().unwrap().execution.sync_active
    }

    /// The button of the window, until everything is done.
    fn all(&self, on: bool) {
        self.cinema.send(Cmd::All(on));
        until("it has begun", 3, || self.cinema.shared().running == Some(on));
        until("it is done", 90, || self.cinema.shared().running.is_none());
    }

    fn dimmed(&self) {
        until("the other lamp of the room is dimmed", 15, || self.lamps()["Shelf lamp"].1 == Some(20));
    }

    fn living_room(&self, on: Option<bool>, brightness: Option<u32>) {
        let s = self.cinema.shared();
        let group = s.bridges[0].shared().home.rooms.iter().find(|r| r.name == "Living room").unwrap().group.clone();
        s.bridges[0].send(bridge::Cmd::Set { target: Target::Room(group), want: Want { on, brightness, tone: None }, moving: false });
    }

    /// Everything as it was, and nothing left to remember.
    #[track_caller]
    fn same(&self, before: &Lamps) {
        let now = self.lamps();
        let other: Vec<String> = now.iter().filter(|(n, l)| before[*n] != **l).map(|(n, l)| format!("{n}: {:?}, now {l:?}", before[n])).collect();
        assert!(other.is_empty(), "{other:#?}");
        let left = self.folder.join("control_8k").read_dir().unwrap().any(|f| f.unwrap().file_name().to_string_lossy().starts_with("lamps-"));
        assert!(!left, "nothing left to remember");
    }

    fn lit(&self) -> Vec<String> {
        self.lamps().into_iter().filter(|l| l.1.0).map(|l| l.0).collect()
    }

    fn restarts(&self) -> usize {
        self.av.has(|l| l["who"] == "box" && l.to_string().contains("doSoftwareRestart"))
    }
}

fn stage() -> Stage {
    stage_with(&[], &[], &[])
}

/// With other options for the Bridges and the television.
fn stage_with(more_a: &[&str], more_b: &[&str], more_tv: &[&str]) -> Stage {
    build(more_a, more_b, more_tv, true)
}

/// Only the Bridges and the Sync Box, which is awake. That is ready much sooner.
fn small() -> Stage {
    build(&[], &[], &[], false).quick()
}

fn build(more_a: &[&str], more_b: &[&str], more_tv: &[&str], devices: bool) -> Stage {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").expect("XDG_CONFIG_HOME, so that the real settings stay untouched"));
    assert!(folder.read_dir().unwrap().next().is_none(), "{folder:?} has to be empty");
    let base: u16 = std::env::var("CONTROL_8K_PORTS").ok().and_then(|p| p.parse().ok()).unwrap_or(47100);
    let (bridge_a, bridge_b, tv, lyngdorf, denon, dune, sync_box) = (base, base + 1, base + 2, base + 4, base + 5, base + 6, base + 7);
    let text = |p: u16| p.to_string();

    let a = Mock::start(&folder, "python3", "mock_bridge.py", &[&[&text(bridge_a), "--rooms", "a"], more_a].concat());
    let b = Mock::start(&folder, "python3", "mock_bridge.py", &[&[&text(bridge_b), "--rooms", "b", "--id", "001788FFFE000002", "--name", "Bridge B"], more_b].concat());
    let tv_ = Mock::start(&folder, "uv", "mock_tv.py", &[&[&text(tv), "--off", "--boot", "2"], more_tv].concat());
    let url = format!("https://{}", host(bridge_a));
    let av = Mock::start(&folder, "python3", "mock_av.py", &["--lyngdorf", &text(lyngdorf), "--denon", &text(denon), "--dune", &text(dune), "--box", &text(sync_box), "--boot", "2", "--bridge", &url]);

    // Pairing, all at the same time.
    let worker = worker::start(|| ());
    until("nothing is paired", 5, || worker.shared().phase == Phase::NotPaired);
    let cinema = start(worker.clone(), || ());
    let bridges = [(bridge_a, A, "Bridge A"), (bridge_b, B, "Bridge B")].map(|(port, id, name)| {
        let found = devices::identify(&host(port)).0;
        let found = found.into_iter().find(|f| matches!(f, Found::Bridge { .. })).expect("a Bridge is known by its answer");
        assert_eq!(found, Found::Bridge { about: About { name: name.into(), id: id.into() }, host: host(port) });
        found
    });
    cinema.add(Found::SyncBox { host: host(sync_box) });
    bridges.into_iter().for_each(|b| cinema.add(b));
    until("both buttons are asked for at the same time", 5, || [A, B].iter().all(|id| need(&cinema, id) == Some(Need::Now(Step::Button))));
    until("all are paired", 20, || cinema.shared().open.is_empty() && worker.shared().phase == Phase::Ready);
    assert_eq!(cinema.shared().note, None);
    // The one whose button was pressed first came first. Here it is always the same one.
    cinema.edit(|h| h.bridges.sort_by(|a, b| a.id.cmp(&b.id)));
    cinema.shared().bridges.sort_by(|a, b| a.id.cmp(&b.id));
    until("both Bridges have told their rooms", 10, || cinema.shared().bridges.iter().filter(|b| b.shared().phase == bridge::Phase::Ready).count() == 2);

    let stage = Stage { folder, a, b, tv_, av, ports: [bridge_a, bridge_b, tv, lyngdorf, denon, dune, sync_box], worker, cinema };
    if devices {
        stage.pair_devices();
    }
    stage
}

impl Stage {
    fn pair_devices(&self) {
        let Self { cinema, tv_, ports: [_, _, tv, lyngdorf, _, dune, _], .. } = self;
        let (tv, lyngdorf, dune) = (*tv, *lyngdorf, *dune);
        cinema.add(Found::Device(Device::new(Role::Tv, Kind::AndroidTv, &host(tv), "TV")));
        let tv = &host(tv);
        until("the television shows a code", 40, || need(cinema, tv) == Some(Need::Now(Step::Code { wrong: false })));
        until("the code can be read", 5, || tv_.has(|l| l["do"] == "code") == 1);
        let code = tv_.lines().iter().find(|l| l["do"] == "code").unwrap()["code"].as_str().unwrap().to_owned();
        // Its first half byte is part of a check, so this one is certainly wrong; any other code would pass that check once in 256 times.
        cinema.code(format!("{}{}", if code.starts_with('0') { '1' } else { '0' }, &code[1..]));
        until("a wrong code is noticed", 20, || need(cinema, tv) == Some(Need::Now(Step::Code { wrong: true })));
        cinema.code(code);
        until("the television is paired", 10, || need(cinema, tv).is_none());
        assert!(cinema.shared().home.devices.iter().any(|d| d.role == Role::Tv && d.cert_sha256.is_some()));
        assert_eq!(cinema.shared().note, None);
        for (port, role) in [(dune, Role::Player), (lyngdorf, Role::Amplifier)] {
            let found = devices::identify(&host(port)).0.into_iter().find(|f| matches!(f, Found::Device(d) if d.role == role)).expect("known by its answer");
            cinema.add(found);
        }
        until("both are taken in", 5, || cinema.shared().open.is_empty() && cinema.shared().home.devices.len() == 4);
        let order: Vec<Role> = cinema.shared().home.devices.iter().map(|d| d.role).collect();
        assert_eq!(order, Role::ALL, "whatever the order of pairing");
        cinema.edit(|h| h.devices.iter_mut().for_each(|d| d.pause = 1));
        until("all are asked for their state", 30, || cinema.shared().states.values().filter(|s| **s == State::Off).count() == 3);
    }
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_film() {
    let Stage { folder, a, b: _b, tv_, av, ports: [bridge_a, bridge_b, ..], worker, cinema } = stage();
    // The film begins.
    let before = lamps(bridge_a);
    let before_b = lamps(bridge_b);
    cinema.send(Cmd::All(true));
    until("it has begun", 3, || cinema.shared().running == Some(true));
    until("everything is on", 60, || cinema.shared().running.is_none());
    assert_eq!(cinema.shared().note, None);
    assert!(worker.shared().status.as_ref().unwrap().execution.sync_active);
    assert_eq!(tv_.has(|l| l["do"] == "key"), 1, "the power key only once");
    let when = |who: &str, what: &str| av.lines().iter().find(|l| l["who"] == who && l.to_string().contains(what)).unwrap_or_else(|| panic!("{who} {what}"))["t"].as_f64().unwrap();
    let (amplifier, player, sync) = (when("lyngdorf", "POWERONMAIN"), when("dune", "main_screen"), when("box", "syncActive"));
    assert!(amplifier + 3.0 <= player && player + 3.0 <= sync, "two seconds to be ready and one to wait each: {amplifier} {player} {sync}");
    until("the other lamp of the room is dimmed", 10, || lamps(bridge_a)["Shelf lamp"].1 == Some(20) || !before["Shelf lamp"].0);
    let during = lamps(bridge_a);
    for (name, lamp) in &during {
        if !["Shelf lamp", "TV strip", "Left bar", "Right bar", "Floor lamp"].contains(&name.as_str()) {
            assert_eq!(*lamp, before[name], "{name} is in another room or a plug");
        }
    }
    assert_eq!(lamps(bridge_b), before_b);

    // The film ends.
    cinema.send(Cmd::All(false));
    until("it has begun", 3, || cinema.shared().running == Some(false));
    until("everything is off", 60, || cinema.shared().running.is_none());
    assert_eq!(cinema.shared().note, None);
    let last = |who: &str, what: &str| av.lines().iter().rev().find(|l| l["who"] == who && l.to_string().contains(what)).unwrap()["t"].as_f64().unwrap();
    assert!(last("box", "syncActive") < last("dune", "standby") && last("dune", "standby") < last("lyngdorf", "POWEROFFMAIN"));
    assert_eq!(tv_.has(|l| l["do"] == "key"), 2);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(lamps(bridge_a), before, "every lamp is as before the film, although the Bridge had its own idea");
    assert!(!folder.join("control_8k").read_dir().unwrap().any(|f| f.unwrap().file_name().to_string_lossy().starts_with("lamps-")), "nothing left to remember");

    assert_eq!(a.has(|l| l["code"] == 429), 0, "the Bridge was never asked too fast");
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_sync_from_elsewhere() {
    let s = stage();
    s.lamp(json!({"name": "Left bar", "on": false})); // the Bridge turns it on after the film, so it has to go off again
    let before = s.lamps();
    s.box_is(json!({"syncActive": true}));
    s.dimmed();
    wait(3.0);
    s.box_is(json!({"syncActive": false}));
    wait(10.0);
    assert!(!s.lamps()["Left bar"].0, "dark as before; its colour stays unknown until it is lit");
    assert_eq!(s.lamps().into_iter().filter(|l| l.0 != "Left bar").collect::<Lamps>(), before.into_iter().filter(|l| l.0 != "Left bar").collect());
    // Once more, and now somebody changes a lamp in between.
    s.box_is(json!({"syncActive": true}));
    s.dimmed();
    s.lamp(json!({"name": "Shelf lamp", "brightness": 60}));
    s.box_is(json!({"syncActive": false}));
    wait(10.0);
    assert_eq!(s.lamps()["Shelf lamp"].1, Some(60), "what somebody has changed stays");
    assert_eq!(s.a.has(|l| l["code"] == 429), 0, "the Bridge was never asked too fast");
}

/// The box starts sync by itself as soon as there is a picture, while the app still waits after the player.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_the_box_is_faster() {
    let s = stage();
    let before = s.lamps();
    s.cinema.edit(|h| h.devices.iter_mut().filter(|d| d.kind == Kind::Dune).for_each(|d| d.pause = 6));
    s.cinema.send(Cmd::All(true));
    until("there is a picture", 60, || s.worker.shared().status.as_ref().is_some_and(|s| s.signal().is_some()));
    s.box_is(json!({"syncActive": true}));
    until("everything is on", 60, || s.cinema.shared().running.is_none());
    s.dimmed();
    wait(2.0);
    s.all(false);
    wait(8.0);
    s.same(&before);
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_stop() {
    let s = stage_with(&[], &[], &["--shutdown", "4"]);
    let tv = host(s.ports[2]);
    let sent = || s.av.has(|l| l["who"] == "lyngdorf" && l.to_string().contains("POWERONMAIN"));
    // Stopping on the way.
    s.cinema.send(Cmd::All(true));
    until("the television comes first", 5, || s.cinema.shared().states.get(&tv) == Some(&State::Switching));
    s.cinema.send(Cmd::Cancel);
    until("it stops soon", 5, || s.cinema.shared().running.is_none());
    wait(3.0);
    assert_eq!(sent(), 0, "nothing comes after it");
    // Stopping while the television goes off, which it does not tell at once, and on again.
    s.all(true);
    s.cinema.send(Cmd::All(false));
    until("the television is told to go off", 60, || s.tv_.has(|l| l["do"] == "key") == 2);
    s.cinema.send(Cmd::Cancel);
    until("it stops soon", 5, || s.cinema.shared().running.is_none());
    s.all(true);
    wait(5.0);
    let state = s.tv_.lines().iter().rev().find(|l| l["do"] == "state").unwrap()["state"].clone();
    assert_eq!(state, "on", "the film has a television again");
}

/// A second click on a device while it is being switched does not switch it back, and stopping while the lamps are remembered is heard.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_two_clicks() {
    let s = stage();
    let amplifier = host(s.ports[3]);
    s.cinema.send(Cmd::One(amplifier.clone()));
    s.cinema.send(Cmd::One(amplifier.clone()));
    until("it is on", 10, || s.cinema.shared().states.get(&amplifier) == Some(&State::On));
    wait(4.0);
    assert_eq!(s.cinema.shared().states[&amplifier], State::On);
    let s = s.quick();
    s.a.silent(|| {
        s.cinema.send(Cmd::All(true));
        wait(0.5);
        s.cinema.send(Cmd::Cancel);
        wait(6.0);
    });
    assert!(!s.sync(), "stopped before it began");
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_lost_bridge() {
    let s = stage();
    // The box loses its Bridge during a film, whose format changes once.
    let picture = "3840 x 2160 @ 59940 - SDR";
    let none = "0 x 0 @ 0 - SDR";
    s.box_is(json!({"connectionState": "disconnected", "contentSpecs": picture}));
    wait(8.0);
    s.box_is(json!({"contentSpecs": none}));
    wait(1.5);
    s.box_is(json!({"contentSpecs": picture}));
    wait(5.0);
    assert_eq!(s.restarts(), 0, "nobody is disturbed");
    s.box_is(json!({"contentSpecs": none}));
    until("the box is started anew after the film", 20, || s.restarts() == 1);
    until("the box is back", 20, || s.worker.shared().phase == Phase::Ready && s.worker.shared().status.as_ref().is_some_and(|s| s.bridge_ok()));
    wait(6.0);
    assert_eq!(s.restarts(), 1);
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_silent_device() {
    let s = stage();
    let [_, _, tv, _, denon, dune, _] = s.ports;
    // A device that does not answer does not stop the others.
    s.cinema.edit(|h| h.devices.iter_mut().filter(|d| d.kind == Kind::Lyngdorf).for_each(|d| d.host = "127.0.0.1:9".into()));
    let amplifiers = |n| until("it is taken in", 5, || s.cinema.shared().home.devices.iter().filter(|d| d.role == Role::Amplifier).count() == n);
    s.cinema.add(Found::Device(Device::new(Role::Amplifier, Kind::Denon, &host(denon), "Receiver")));
    amplifiers(2);
    // An address that is typed in brings one more device, even when it is of the same kind, and leaves the known ones as they are.
    s.cinema.search(Some(host(s.ports[3])));
    until("it is found", 20, || s.cinema.shared().search == Search::Done);
    let second = s.cinema.shared().open.iter().map(|o| o.what.clone()).find(|f| matches!(f, Found::Device(d) if d.kind == Kind::Lyngdorf));
    s.cinema.add(second.expect("another one of the same kind"));
    amplifiers(3);
    s.all(true);
    assert!(matches!(s.cinema.shared().note, Some(Note::Silent(_, Kind::Lyngdorf))));
    let on = |p: u16| s.cinema.shared().states.get(&host(p)) == Some(&State::On);
    assert!(on(tv) && on(denon) && on(dune), "{:?}", s.cinema.shared().states);
}

/// An earlier version has paired a player as a television, and it does not answer like one. The app corrects that without being asked.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_player_paired_as_a_television() {
    let s = stage();
    let player = host(s.ports[5]);
    let right = s.cinema.shared().home.devices.clone();
    let of = |s: &Stage| s.cinema.shared().home.devices.iter().find(|d| d.host == player).cloned().unwrap();
    s.cinema.edit(|h| {
        let at = h.devices.iter().position(|d| d.host == player).unwrap();
        let old = h.devices.remove(at);
        h.devices.insert(0, Device { role: Role::Tv, kind: Kind::AndroidTv, cert_sha256: Some("a".into()), ..old });
    });
    let _ = s.cinema.poke.send(());
    until("it is known as a player", 40, || of(&s).kind == Kind::Dune);
    assert_eq!(s.cinema.shared().home.devices, right, "everything is as if it had been known at once");
    until("it tells whether it is on", 10, || s.cinema.shared().states.get(&player) == Some(&State::Off));
    assert_eq!(config::load_home().0.devices, right, "also after a new start");
    s.all(true);
    assert_eq!(s.cinema.shared().states.get(&player), Some(&State::On));

    // What somebody has chosen stays, also when it is paired once more.
    s.cinema.is_a(&player, Role::Amplifier);
    let found = devices::identify(&player).0.into_iter().find(|f| matches!(f, Found::Device(d) if d.kind == Kind::Dune)).unwrap();
    s.cinema.add(found);
    until("it is taken in", 10, || s.cinema.shared().open.is_empty());
    assert_eq!((of(&s).role, s.cinema.shared().home.devices.len()), (Role::Amplifier, 4));
}

/// The Bridge does not answer when the film ends.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_bridge_away_at_the_end() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(2.0);
    s.a.silent(|| {
        s.all(false);
        wait(12.0);
        assert!(s.cinema.shared().bridges[0].shared().refused, "the window says so");
    });
    wait(25.0);
    s.same(&before);
}

/// The Bridge does not answer when the film ends, and when it is back the next one is already running.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_bridge_away_between_films() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(2.0);
    s.a.silent(|| {
        s.box_is(json!({"syncActive": false}));
        wait(14.0);
        s.box_is(json!({"syncActive": true}));
        wait(8.0);
    });
    wait(18.0);
    assert_eq!(s.lamps()["Shelf lamp"].1, Some(20), "dimmed during the second film");
    s.box_is(json!({"syncActive": false}));
    wait(12.0);
    s.same(&before);
}

/// The Bridge does not answer when the film begins.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_bridge_away_at_the_start() {
    let s = small();
    let before = s.lamps();
    s.a.silent(|| {
        s.box_is(json!({"syncActive": true}));
        wait(10.0);
    });
    until("dimmed although late", 20, || s.lamps()["Shelf lamp"].1 == Some(20));
    wait(2.0);
    s.box_is(json!({"syncActive": false}));
    wait(12.0);
    s.same(&before);
}

/// What the user asks for in the app counts more than what was before the film.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_good_night() {
    let s = small();
    s.all(true);
    s.dimmed();
    wait(1.0);
    s.box_is(json!({"syncActive": false}));
    wait(1.5); // the app does not know yet whether the film goes on
    s.cinema.lamps(|| bridge::Cmd::AllOff(None));
    wait(12.0);
    assert_eq!(s.lit(), ["Radio plug"], "all lamps stay off, and a plug is no lamp");
    // Off during the film, on again before its end is certain.
    s.living_room(Some(true), None);
    wait(3.0);
    s.all(true);
    s.dimmed();
    s.living_room(Some(false), None);
    wait(2.0);
    s.box_is(json!({"syncActive": false}));
    wait(1.5);
    s.living_room(Some(true), Some(35));
    wait(12.0);
    let now = s.lamps();
    assert!(AREA.iter().chain(&["Shelf lamp"]).all(|n| now[*n].0 && now[*n].1 == Some(35)), "{now:?}");
}

/// Sync is started again before the app has given the film up, and once more at once after the end.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_on_again() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(2.0);
    s.box_is(json!({"syncActive": false}));
    until("the app sees it", 5, || !s.sync());
    wait(0.5);
    s.all(true);
    assert!(s.sync());
    wait(3.0);
    s.all(false);
    wait(0.5);
    s.all(true);
    wait(6.0);
    s.all(false);
    wait(10.0);
    s.same(&before);
}

/// Off while the lamps are still on their way.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_off_at_once() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    until("on its way", 10, || s.lamps()["Shelf lamp"].1.unwrap() < 37);
    s.all(false);
    assert!(s.cinema.busy(), "the window waits for the lamps");
    until("the window can go", 20, || !s.cinema.busy());
    s.same(&before);
}

/// The box loses its power during the film. After a while the lamps come back, and nothing happens when the box is there again.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_box_without_power() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(2.0);
    s.box_is(json!({"syncActive": false})); // that is how it comes back
    s.av.silent(|| {
        tell(s.ports[0], "/_test/stream", json!({"active": false})); // the Bridge notices it after some seconds
        until("the lamps come back without it", 50, || s.lamps()["Shelf lamp"].1 == Some(40));
        wait(6.0);
        s.same(&before);
        AREA.iter().for_each(|n| s.lamp(json!({"name": n, "on": false})));
    });
    until("the box is back", 40, || s.worker.shared().phase == Phase::Ready);
    wait(10.0);
    assert!(s.lit().iter().all(|n| !AREA.contains(&n.as_str())), "what somebody has switched off stays off: {:?}", s.lit());
}

/// The box does not answer when it is told to stop, and the film goes on.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_box_does_not_stop() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(3.0);
    s.cinema.edit(|h| h.devices.iter_mut().for_each(|d| d.pause = 0));
    let running = s.av.silent(|| {
        s.cinema.send(Cmd::All(false));
        wait(5.0);
        s.cinema.send(Cmd::Cancel);
        until("stopped", 30, || s.cinema.shared().running.is_none());
        s.lamps()["Shelf lamp"].1
    });
    assert_eq!(running, Some(20), "still dimmed, because the film goes on");
    until("the box is back", 40, || s.worker.shared().phase == Phase::Ready);
    wait(3.0);
    if s.sync() {
        assert_eq!(s.lamps()["Shelf lamp"].1, Some(20), "still dimmed");
        s.box_is(json!({"syncActive": false}));
    }
    wait(12.0);
    s.same(&before);
}

/// The second Bridge has an area with the same name, in the bedroom.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_same_name() {
    let s = build(&[], &["--area", "TV area"], &[], false).quick();
    let before = lamps(s.ports[1]);
    s.all(true);
    s.dimmed();
    wait(3.0);
    assert_eq!(lamps(s.ports[1]), before, "the bedroom has nothing to do with the film");
    tell(s.ports[1], "/_test/light", json!({"name": "Bed left", "on": false}));
    s.all(false);
    wait(8.0);
    assert!(!lamps(s.ports[1])["Bed left"].0, "it stays off");
    assert_eq!(s.b.has(|l| l["code"] == 429), 0);
}

/// Lamps that somebody switches at the wall between the end of the film and the moment in which the app believes it.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wall_switch() {
    let s = stage_with(&["--keep"], &[], &[]);
    for name in ["Floor lamp", "TV strip"] {
        s.lamp(json!({"name": name, "on": false}));
    }
    let before = s.lamps();
    s.box_is(json!({"syncActive": true}));
    s.dimmed();
    wait(3.0);
    s.box_is(json!({"syncActive": false}));
    until("the app knows that the film may be over", 10, || s.cinema.shared().ending);
    wait(1.0);
    s.lamp(json!({"name": "Floor lamp", "on": true}));
    s.lamp(json!({"name": "Left bar", "on": false}));
    wait(12.0);
    let now = s.lamps();
    assert!(now["Floor lamp"].0 && !now["Left bar"].0, "what somebody has switched stays: {now:?}");
    assert_eq!((&now["TV strip"], &now["Right bar"], &now["Shelf lamp"]), (&before["TV strip"], &before["Right bar"], &before["Shelf lamp"]));
}

/// When the window may be closed.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_window_waits() {
    let s = small();
    let before = s.lamps();
    s.box_is(json!({"syncActive": true}));
    s.dimmed();
    wait(3.0);
    assert!(!s.cinema.busy(), "a film may go on without the app");
    s.box_is(json!({"syncActive": false}));
    until("the window waits", 10, || s.cinema.busy());
    until("the window can go", 40, || !s.cinema.busy());
    s.same(&before);
    // Several rooms, faster than the Bridge takes them.
    {
        let shared = s.cinema.shared();
        let home = shared.bridges[0].shared().home.clone();
        home.rooms.iter().for_each(|r| shared.bridges[0].send(bridge::Cmd::Set { target: Target::Room(r.group.clone()), want: Want::on(false), moving: false }));
    }
    until("the window can go", 20, || !s.cinema.busy());
    assert_eq!(s.lit(), ["Radio plug"]);
}

/// On, off after a moment and at once on again.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_in_quick_order() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    wait(0.3);
    s.all(false);
    s.all(true);
    assert!(s.sync());
    wait(8.0);
    s.all(false);
    wait(12.0);
    s.same(&before);
}

/// Made-up WiZ lamps: a shelf at 10 %, a corner at 60 %, a dark one over the kitchen, and a plug.
struct Wiz {
    mock: Mock,
    port: u16,
}

const WIZ: [&str; 3] = ["aa0000000001", "aa0000000002", "aa0000000003"];

impl Wiz {
    fn start(folder: &std::path::Path, base: u16) -> Self {
        Self { mock: Mock::start(folder, "python3", "mock_wiz.py", &[&(base + 8).to_string(), "--plug"]), port: base + 8 }
    }

    /// Paired is not the word: they are asked, and that is all.
    fn found_by(self, cinema: &Cinema) -> Self {
        for i in 0..4 {
            cinema.search(Some(host(self.port + i)));
            until("the search is over", 20, || cinema.shared().search == Search::Done);
            assert_eq!(cinema.shared().new_lamps, i < 3, "a plug is no lamp");
        }
        until("all lamps have answered", 10, || {
            let s = cinema.shared();
            s.bridges.iter().any(|b| b.id == wiz::ID && b.shared().lights.len() == 3 && b.shared().lights.values().all(|l| !l.silent))
        });
        self
    }

    fn tell(&self, what: &str, body: Value) {
        tell(self.port, &format!("/_test/{what}"), body);
    }

    /// What the lamps and the plug say, without the strength of the Wi-Fi.
    fn all(&self) -> Vec<Value> {
        wiz_lamps(self.port)
    }

    fn lit(&self) -> Vec<bool> {
        self.all().iter().map(|l| l["state"] == true).collect()
    }

    /// How often the app has told a lamp something.
    fn told(&self) -> usize {
        self.mock.has(|l| l["who"] == "app" && l["do"] == "setPilot")
    }
}

fn wiz_lamps(port: u16) -> Vec<Value> {
    let https = crate::net::Https::new(&host(port), None);
    let mut all: Vec<Value> = serde_json::from_str(&https.call("GET", "/_test/state", None, None).unwrap()).unwrap();
    all.iter_mut().for_each(|l| drop(l.as_object_mut().unwrap().remove("rssi")));
    all
}

fn wiz_thread(cinema: &Cinema) -> bridge::Handle {
    cinema.shared().bridges.iter().find(|b| b.id == wiz::ID).unwrap().clone()
}

/// The WiZ lamps go off when the film begins and come back as they were when it ends, whoever starts it. The plug stays on.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_film() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let (before, hue) = (w.all(), s.lamps());
    assert_eq!(w.lit(), [true, true, false, true]);
    assert_eq!(w.told(), 0, "finding them switches nothing");
    for from_elsewhere in [false, true] {
        if from_elsewhere { s.box_is(json!({"syncActive": true})) } else { s.all(true) }
        until("they are dark", 10, || w.lit() == [false, false, false, true]);
        s.dimmed();
        wait(3.0);
        assert_eq!(w.lit(), [false, false, false, true]);
        if from_elsewhere { s.box_is(json!({"syncActive": false})) } else { s.all(false) }
        until("they are lit again", 15, || w.lit() == [true, true, false, true]);
        wait(8.0);
        assert_eq!(w.all(), before);
        s.same(&hue);
    }
    // Without the other Hue lamps they still go off. One of them is not wanted, and one is lit by somebody during the film.
    s.cinema.edit(|h| h.dim.on = false);
    s.cinema.wiz_in_films(Some(WIZ[1]), false);
    w.tell("light", json!({"lamp": 2, "state": true}));
    wait(1.0);
    s.all(true);
    until("two of them are dark", 10, || w.lit() == [false, true, false, true]);
    w.tell("light", json!({"lamp": 0, "state": true, "dimming": 77}));
    wait(6.0);
    w.tell("light", json!({"lamp": 0, "state": false}));
    wait(1.0);
    let told = w.told();
    s.all(false);
    until("the other one comes back", 15, || w.lit() == [false, true, true, true]);
    wait(6.0);
    assert_eq!((w.lit(), w.told()), (vec![false, true, true, true], told + 1), "what somebody has switched is left alone");
    // With music the room stays as it is.
    s.box_is(json!({"mode": "music", "syncActive": true}));
    wait(6.0);
    assert_eq!(w.told(), told + 1);
}

/// All lamps off in the middle of a film, and on again as they were before it.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_good_night() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let (before, hue) = (w.all(), s.lamps());
    let lit = s.lit().len() + lamps(s.ports[1]).values().filter(|l| l.0).count() + 2 - 1; // one of them is a plug
    s.all(true);
    until("they are dark", 10, || !w.lit()[0] && !w.lit()[1]);
    s.dimmed();
    wait(3.0);
    s.cinema.all_off();
    until("everything is dark but the plug", 15, || s.lit() == ["Radio plug"] && !lamps(s.ports[1]).values().any(|l| l.0) && w.lit() == [false, false, false, true]);
    wait(12.0);
    assert!(!s.sync(), "the film has ended with it");
    assert_eq!((s.lit(), w.lit()), (vec!["Radio plug".to_owned()], vec![false, false, false, true]), "nothing comes back by itself");
    assert_eq!(s.cinema.shared().kept_light().unwrap().1, lit);

    // A light in the night, and off again: what was in the evening is still known.
    s.living_room(Some(true), Some(10));
    until("a light in the night", 5, || s.lamps()["Shelf lamp"].0);
    wait(3.0);
    s.cinema.all_off();
    until("dark again", 10, || s.lit() == ["Radio plug"]);
    wait(3.0);
    assert_eq!(s.cinema.shared().kept_light().unwrap().1, lit);
    s.cinema.again();
    wait(8.0);
    let now = s.lamps();
    let other: Vec<String> = now.iter().filter(|(n, l)| hue[*n] != **l).map(|(n, l)| format!("{n}: {:?}, now {l:?}", hue[n])).collect();
    assert!(other.is_empty(), "as before the film: {other:#?}");
    assert_eq!(w.all(), before);
}

/// Everything is switched off with another device right after the film, and no lamp was dimmed for it. Nothing is lit in the dark home, but it
/// can be lit again.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_bed_without_the_app() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    s.cinema.edit(|h| h.dim.on = false);
    s.box_is(json!({"syncActive": true}));
    until("they are dark", 15, || w.lit()[..2] == [false, false]);
    wait(6.0);
    s.box_is(json!({"syncActive": false}));
    wait(1.0); // until then the box still leads its lamps
    for port in &s.ports[..2] {
        lamps(*port).iter().filter(|(_, l)| l.0).for_each(|(name, _)| tell(*port, "/_test/light", json!({"name": name, "on": false})));
    }
    assert_eq!((s.lit(), &w.lit()[..3]), (vec![], &[false; 3][..]));
    wait(12.0);
    assert_eq!((s.lit(), &w.lit()[..3]), (vec![], &[false; 3][..]), "nobody is woken up");
    assert_eq!(s.cinema.shared().kept_light().unwrap().1, 2);
    s.cinema.again();
    until("they are lit again", 10, || w.lit()[..3] == [true, true, false]);
}

/// The app on another device has switched the lamps off for the film a moment earlier, and it is closed when the film ends.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_two_apps() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let before = w.all();
    s.cinema.watch(bridge::Eyes::Lights);
    wait(3.0);
    s.box_is(json!({"syncActive": true}));
    (0..2).for_each(|i| w.tell("light", json!({"lamp": i, "state": false})));
    wait(6.0);
    assert_eq!(w.told(), 0, "there is nothing left to switch");
    s.box_is(json!({"syncActive": false}));
    until("they are lit again", 20, || w.all() == before);
}

/// Somebody opens the window and presses at once, before any lamp has been asked: all lamps come back later.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_all_off_at_once() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let both = || (s.lamps(), lamps(s.ports[1]), w.all());
    let before = both();
    let second = start(s.worker.clone(), || ());
    second.all_off();
    until("everything is dark but the plug", 15, || s.lit() == ["Radio plug"] && !lamps(s.ports[1]).values().any(|l| l.0) && w.lit() == [false, false, false, true]);
    wait(3.0);
    second.again();
    wait(8.0);
    assert_eq!(both(), before);
}

/// The film has ended a moment ago, or ends with the key: the Bridge brings the lamps around the television to a setting of its own, and still
/// all are dark at the end. Until then a window on a computer does not close.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_all_off_right_after_the_film() {
    let s = small();
    for wait_for in [0.0, 0.4, 1.0] {
        s.all(true);
        s.dimmed();
        wait(3.0);
        if wait_for > 0.0 {
            s.box_is(json!({"syncActive": false}));
            wait(wait_for);
        }
        s.cinema.all_off();
        until("the window can go", 40, || !s.cinema.busy());
        assert_eq!(s.lit(), ["Radio plug"], "after {wait_for} s");
        wait(5.0);
        assert_eq!(s.lit(), ["Radio plug"], "after {wait_for} s");
        s.cinema.again();
        wait(4.0);
    }
}

/// Pressed by mistake during the film, and on again at once, by the same key or with a scene.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_all_off_by_mistake() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(3.0);
    s.cinema.all_off();
    wait(2.0);
    s.cinema.again();
    until("the lamps are as before the film", 20, || s.lamps() == before);
    wait(6.0);
    assert_eq!(s.lamps(), before, "and they stay so");

    // The Bridge has not even answered yet when the key is pressed again.
    s.a.silent(|| {
        s.cinema.all_off();
        wait(0.3);
        s.cinema.again();
        wait(0.3);
    });
    until("that is done", 30, || !s.cinema.busy());
    assert_eq!((s.lamps(), s.cinema.shared().kept_light()), (before, None), "used up: it must not be offered another time");

    s.all(true);
    s.dimmed();
    wait(3.0);
    s.cinema.all_off();
    wait(2.0);
    let bridge = s.cinema.shared().bridges[0].clone();
    let evening = bridge.shared().home.scenes.iter().find(|s| s.name == "Evening").unwrap().clone();
    bridge.send(bridge::Cmd::Scene(evening.id.clone()));
    until("that is done", 30, || !bridge.shared().busy());
    wait(5.0);
    assert!(evening.shown(&bridge.shared().lights), "{:?}", s.lamps());
}

/// A dimmed lamp goes off during the film or while the lamps are coming back: later it is as bright as before the film.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_dimmed_and_switched_off() {
    let s = small();
    let shelf = s.lamps()["Shelf lamp"].1;
    s.all(true);
    s.dimmed();
    wait(5.0);
    s.lamp(json!({"name": "Shelf lamp", "on": false}));
    wait(3.0);
    s.all(false);
    wait(8.0);
    s.living_room(Some(false), None);
    wait(3.0);
    let lamp = |on| {
        let b = s.cinema.shared().bridges[0].clone();
        let id = b.shared().lights.values().find(|l| l.name == "Shelf lamp").unwrap().id.clone();
        b.send(bridge::Cmd::Set { target: Target::Lamp(id), want: Want::on(on), moving: false });
    };
    lamp(true);
    until("the lamp is lit", 10, || s.lamps()["Shelf lamp"].0);
    wait(1.0);
    assert_eq!(s.lamps()["Shelf lamp"].1, shelf);

    s.living_room(Some(true), None);
    wait(3.0);
    s.all(true);
    s.dimmed();
    wait(5.0);
    s.cinema.send(Cmd::All(false));
    until("the lamps are coming back", 30, || s.cinema.shared().bridges[0].shared().restoring);
    s.living_room(Some(false), None);
    until("that is done", 30, || !s.cinema.busy());
    wait(3.0);
    s.living_room(Some(true), None);
    until("the lamp is lit", 10, || s.lamps()["Shelf lamp"].0);
    wait(1.0);
    assert_eq!(s.lamps()["Shelf lamp"].1, shelf);
}

/// The same in the middle of a film that was started elsewhere: the Sync Box has not said yet that it shows one, and still the film ends.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_all_off_before_the_box_answers() {
    let s = small();
    s.box_is(json!({"syncActive": true}));
    until("the film runs", 10, || s.sync());
    wait(6.0);
    let sync_box = worker::start(|| ());
    let second = start(sync_box.clone(), || ());
    until("the box is known", 5, || sync_box.shared().host.is_some());
    assert!(sync_box.shared().status.is_none());
    second.all_off();
    until("the film has ended", 15, || !s.sync());
    until("everything is dark but the plug", 25, || s.lit() == ["Radio plug"]);
    wait(10.0);
    assert_eq!(s.lit(), ["Radio plug"]);
}

/// The way back while a lamp cannot be reached: it can be tried again. A lamp that was used elsewhere since is lit as it was last.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_way_back() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let (before, hue) = (w.all(), s.lamps());
    s.cinema.all_off();
    until("everything is dark but the plug", 15, || s.lit() == ["Radio plug"] && w.lit() == [false, false, false, true]);
    w.tell("lose", json!({"lamp": 0, "questions": 30, "answers": 0}));
    s.cinema.again();
    until("the others are lit", 10, || w.all()[1] == before[1] && s.lamps() == hue);
    until("that is done", 10, || !wiz_thread(&s.cinema).shared().busy());
    assert_eq!(s.cinema.shared().kept_light().unwrap().1, 1);
    w.tell("lose", json!({"lamp": 0, "questions": 0, "answers": 0}));
    s.cinema.again();
    until("this one, too", 10, || w.all() == before);

    // Pressed again before the lamp has answered: what is used up must not be offered another time.
    until("that is done", 10, || !s.cinema.busy());
    w.tell("lose", json!({"lamp": 0, "questions": 1, "answers": 0}));
    s.cinema.all_off();
    wait(0.1);
    s.cinema.again();
    until("that is done", 20, || !s.cinema.busy());
    assert_eq!((w.all(), s.lamps(), s.cinema.shared().kept_light()), (before, hue, None));

    let t = wiz_thread(&s.cinema);
    let switch = |on| t.send(bridge::Cmd::Set { target: Target::Lamp(WIZ[0].into()), want: Want::on(on), moving: false });
    s.cinema.watch(bridge::Eyes::Lights);
    switch(false);
    until("it is dark", 10, || !w.lit()[0]);
    w.tell("light", json!({"lamp": 0, "state": true, "dimming": 35, "temp": 4000}));
    w.tell("light", json!({"lamp": 0, "state": false}));
    wait(3.0);
    switch(true);
    until("it is lit", 10, || w.lit()[0]);
    assert_eq!((&w.all()[0]["dimming"], &w.all()[0]["temp"]), (&json!(35), &json!(4000)));
}

/// A lamp without power, one that hears only the third question, and one whose answer gets lost.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_silent_lamp() {
    let s = small();
    let w = Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema);
    let before = w.all();
    w.tell("lose", json!({"lamp": 0, "questions": 2, "answers": 1}));
    w.tell("power", json!({"lamp": 2, "on": false}));
    s.box_is(json!({"syncActive": true}));
    until("both are dark although it was difficult", 20, || w.lit()[..2] == [false, false]);
    wait(3.0);
    // One is without power when the film ends, and it comes back a moment later. A lamp that gets power lights up by itself.
    w.tell("power", json!({"lamp": 1, "on": false}));
    s.box_is(json!({"syncActive": false}));
    until("the other one does not wait for it", 15, || w.all()[0] == before[0]);
    let silent = || wiz_thread(&s.cinema).shared().lights.values().filter(|l| l.silent).map(|l| l.id.clone()).collect::<Vec<_>>();
    until("the page says who is silent", 15, || silent() == WIZ[1..]);
    // Nobody has to wait for that one.
    let start = Instant::now();
    wiz_thread(&s.cinema).send(bridge::Cmd::Set { target: Target::Lamp(WIZ[0].into()), want: Want::on(false), moving: false });
    until("a press works at once", 10, || !w.lit()[0]);
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    w.tell("power", json!({"lamp": 1, "on": true}));
    until("it is seen again", 40, || silent() == WIZ[2..]);
    wait(3.0);
    assert!(w.lit()[1]);
    // One that refuses is told in the window.
    w.tell("refuse", json!({"lamp": 0, "active": true}));
    let lamp = wiz_thread(&s.cinema);
    lamp.send(bridge::Cmd::Set { target: Target::Lamp(WIZ[0].into()), want: Want::on(false), moving: false });
    until("the window says it", 10, || lamp.shared().refused);
    lamp.send(bridge::Cmd::Look);
    lamp.send(bridge::Cmd::Again(1, Default::default()));
    until("something else has worked", 10, || !lamp.shared().refused);
    w.tell("light", json!({"lamp": 0, "state": true}));
    s.box_is(json!({"syncActive": true}));
    until("it says so at a film, too", 15, || lamp.shared().refused);
}

/// The app is closed during the film: the lamps come back with its end, or are offered when it was long ago.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_app_gone() {
    // SAFETY: nothing else runs in this process yet.
    unsafe { std::env::set_var("CONTROL_8K_WIZ", "1") };
    let base: u16 = std::env::var("CONTROL_8K_PORTS").unwrap().parse().unwrap();
    let lit = || wiz_lamps(base + 8).iter().map(|l| l["state"] == true).collect::<Vec<_>>();
    let (before, now) = app_gone("20", |_| assert_eq!(lit(), [false, false, false, true]), |cinema| {
        cinema.send(Cmd::All(false));
        until("they are lit again", 20, || lit() == [true, true, false, true]);
    });
    assert_eq!(format!("{now:?}"), before, "as before the film");
}

/// A search asks every address of the home network. Nothing is switched, and the names come later when the router knows them.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wiz_search() {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
    let ip = |lines: &[&str]| lines.iter().for_each(|l| assert!(Command::new("ip").args(l.split(' ')).status().unwrap().success(), "ip {l}"));
    ip(&["address add 10.9.1.77/24 dev lo", "address add 10.9.1.21/24 dev lo", "address add 10.9.1.22/24 dev lo", "address add 10.9.1.23/24 dev lo", "address add 10.9.1.24/24 dev lo", "route replace 224.0.0.0/4 dev lo src 10.9.1.77"]);
    let mock = Mock::start(&folder, "python3", "mock_wiz.py", &["47108", "--plug", "--hosts", "10.9.1.21,10.9.1.22,10.9.1.23,10.9.1.24"]);
    let (_w, cinema) = first_start();
    cinema.search(None);
    until("the search is over", 40, || cinema.shared().search == Search::Done);
    let found = || cinema.shared().home.wiz.iter().map(|l| (l.id.clone(), l.host.clone(), l.name.clone(), l.film, l.colours, l.whites)).collect::<Vec<_>>();
    let lamp = |i: usize, colours| (WIZ[i].to_owned(), format!("10.9.1.{}", 21 + i), format!("WiZ {}", ["0001", "0002", "0003"][i]), true, colours, Some((2200, 6500)));
    assert_eq!(found(), [lamp(0, true), lamp(1, false), lamp(2, true)]);
    assert!(cinema.shared().new_lamps);
    assert_eq!(mock.has(|l| l["do"] == "setPilot"), 0);
    // The router has given two of them each other's address. Until the next search nobody switches the wrong one.
    cinema.wiz_in_films(Some(WIZ[0]), false);
    tell(47108, "/_test/mac", json!({"lamp": 0, "mac": "bbbbbbbbbbbb"}));
    tell(47108, "/_test/mac", json!({"lamp": 1, "mac": WIZ[0]}));
    tell(47108, "/_test/mac", json!({"lamp": 0, "mac": WIZ[1]}));
    let t = wiz_thread(&cinema);
    t.send(bridge::Cmd::Set { target: Target::Lamp(WIZ[0].into()), want: Want::on(false), moving: false });
    t.send(bridge::Cmd::AllOff(None));
    until("that is done", 30, || !t.shared().busy());
    assert_eq!(mock.has(|l| l["do"] == "setPilot"), 0);
    cinema.search(None);
    until("the search is over", 40, || cinema.shared().search == Search::Done);
    let hosts = |id: &str| cinema.shared().home.wiz.iter().find(|l| l.id == id).map(|l| (l.host.clone(), l.film));
    assert_eq!((hosts(WIZ[0]), hosts(WIZ[1])), (Some(("10.9.1.22".into(), false)), Some(("10.9.1.21".into(), true))));
    assert!(!cinema.shared().new_lamps, "all of them were known");
    until("it is switched where it is now", 20, || {
        t.send(bridge::Cmd::Set { target: Target::Lamp(WIZ[0].into()), want: Want::on(false), moving: false });
        wait(1.0);
        wiz_lamps(47108)[1]["state"] == false
    });
    cinema.remove_wiz();
    assert!(cinema.shared().bridges.is_empty() && config::load_home().0.wiz.is_empty());
}

/// A room comes back as it was: each lamp with its own brightness and colour, and a lamp that was dark stays dark.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_room_as_before() {
    let s = small();
    s.lamp(json!({"name": "Left bar", "on": false}));
    s.lamp(json!({"name": "Floor lamp", "brightness": 25.0}));
    s.cinema.watch(bridge::Eyes::Lights);
    wait(4.0);
    let before = s.lamps();
    for on in [false, true] {
        s.living_room(Some(on), None);
        until("it is done", 10, || s.lamps()["Floor lamp"].0 == on && s.lamps()["Shelf lamp"].0 == on);
        wait(3.0);
        if !on {
            let now = s.lamps();
            assert_eq!(s.lit(), ["Kitchen ceiling", "Kitchen counter", "Radio plug"], "a plug is no lamp");
            assert!(!now["Left bar"].0);
        }
    }
    assert_eq!(s.lamps(), before);
    // Everything off and on again. A plug is never touched, and somebody who has switched a lamp on since loses nothing.
    let b = lamps(s.ports[1]);
    s.cinema.all_off();
    until("everything is dark", 10, || s.lit() == ["Radio plug"] && lamps(s.ports[1]).values().all(|l| !l.0));
    wait(3.0);
    s.cinema.again();
    until("everything is back", 15, || s.lamps() == before && lamps(s.ports[1]) == b);
}

/// Only a helper of the next ones: the app until the middle of the film, then it is gone at once.
#[test]
#[ignore = "started by cinema_app_gone and cinema_late_at_night"]
fn half_a_film() {
    let s = small();
    let level = std::env::var("CONTROL_8K_LEVEL").map_or(20, |l| l.parse().unwrap());
    s.cinema.edit(|h| h.dim.level = level);
    let wiz = std::env::var("CONTROL_8K_WIZ").is_ok().then(|| Wiz::start(&s.folder, s.ports[0]).found_by(&s.cinema));
    std::fs::write(s.folder.join("before.txt"), format!("{:?}", s.lamps())).unwrap();
    s.all(true);
    until("the other lamp is dimmed or off", 15, || s.lamps()["Shelf lamp"].1 == Some(20) || !s.lamps()["Shelf lamp"].0);
    wait(3.0);
    let mocks = [&s.a, &s.b, &s.tv_, &s.av].into_iter().chain(wiz.as_ref().map(|w| &w.mock));
    std::fs::write(s.folder.join("devices"), mocks.map(|m| m.child.id().to_string()).collect::<Vec<_>>().join(" ")).unwrap();
    std::process::exit(0); // the made-up devices stay
}

/// Plays half a film, does something without the app, starts it again and does the rest. Gives the lamps before and at the end.
fn app_gone(level: &str, between: impl Fn(u16), rest: impl Fn(&Cinema)) -> (String, Lamps) {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
    let base: u16 = std::env::var("CONTROL_8K_PORTS").unwrap().parse().unwrap();
    let mut first = Command::new(std::env::current_exe().unwrap());
    assert!(first.args(["--ignored", "--exact", "--nocapture", "cinema::tests::half_a_film"]).env("CONTROL_8K_LEVEL", level).status().unwrap().success());
    between(base);
    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    until("the box is there", 10, || worker.shared().phase == Phase::Ready);
    wait(4.0);
    rest(&cinema);
    wait(12.0);
    let now = lamps(base);
    let _ = Command::new("kill").args(std::fs::read_to_string(folder.join("devices")).unwrap().split(' ')).status();
    (std::fs::read_to_string(folder.join("before.txt")).unwrap(), now)
}

/// The app is closed during the film and started again before its end.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_app_gone() {
    let (before, now) = app_gone("20", |_| (), |cinema| cinema.send(Cmd::All(false)));
    assert_eq!(format!("{now:?}"), before, "as before the film");
}

/// The film has switched the other lamps off and ends without the app, which is started much later.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_late_at_night() {
    let (_, now) = app_gone("0", |base| tell(base + 7, "/_test/box", json!({"syncActive": false})), |cinema| {
        assert_eq!(cinema.shared().kept_light().map(|l| l.1), Some(1), "but it is offered");
    });
    assert!(!now["Shelf lamp"].0, "nothing is lit in the night");
}

/// Scenes, single lamps and colours, and a hand that moves a slider.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_lights() {
    let s = small();
    let typed = host(s.ports[6]);
    assert!(devices::identify(&typed).0.contains(&Found::SyncBox { host: typed }), "a Sync Box is known by its address too");
    let bridge = s.cinema.shared().bridges[0].clone();
    let home = bridge.shared().home.clone();
    let room = home.rooms.iter().find(|r| r.name == "Living room").unwrap().clone();
    let lamp = |name: &str| Target::Lamp(bridge.shared().lights.values().find(|l| l.name == name).unwrap().id.clone());
    let set = |target: Target, want, moving| bridge.send(bridge::Cmd::Set { target, want, moving });

    let evening = home.scenes.iter().find(|s| s.name == "Evening").unwrap().clone();
    assert_eq!(evening.room, room.id);
    assert!(!evening.shown(&bridge.shared().lights));
    bridge.send(bridge::Cmd::Scene(evening.id.clone()));
    assert!(evening.shown(&bridge.shared().lights), "the window shows it at once");
    until("the lamps show the scene", 5, || s.lamps()["Floor lamp"].2 == Some(447) && s.lamps()["Shelf lamp"].1 == Some(30));
    wait(4.0);
    assert!(evening.shown(&bridge.shared().lights), "and the Bridge says so too");

    set(lamp("Floor lamp"), Want::tone(Tone::Colour(0.0, 1.0)), false);
    set(lamp("Left bar"), Want::on(false), false);
    until("one lamp is red and one is off", 5, || s.lamps()["Floor lamp"].2.is_none() && !s.lamps()["Left bar"].0);
    let red = s.lamps()["Floor lamp"].3.clone();
    assert!(red.contains("0.7") || red.contains("0.69"), "{red}");
    wait(3.0);
    assert!(!evening.shown(&bridge.shared().lights));
    set(Target::Room(room.group.clone()), Want::tone(Tone::White(250)), false);
    until("the room is white", 5, || s.lamps()["Floor lamp"].2 == Some(250) && s.lamps()["Shelf lamp"].2 == Some(250));
    assert!(!s.lamps()["Left bar"].0, "a colour lights nothing");

    // A slider that is moved much faster than the Bridge takes it.
    let before = s.a.has(|l| l["do"] == "grouped_light");
    for level in 31..=90 {
        set(Target::Room(room.group.clone()), Want::brightness(level), level < 90);
        wait(0.02);
    }
    until("the last value arrives", 8, || s.lamps()["Shelf lamp"].1 == Some(90));
    let sent = s.a.has(|l| l["do"] == "grouped_light") - before;
    assert!(sent < 40, "what was overtaken is left out: {sent}");
    until("nothing waits any more", 5, || !bridge.shared().busy());

    // An arrow key that is held down: every step is meant as the last one.
    let before = s.a.has(|l| l["do"] == "grouped_light");
    for level in 21..=80 {
        set(Target::Room(room.group.clone()), Want::brightness(level), false);
        wait(0.03);
    }
    until("the last value arrives soon", 4, || s.lamps()["Shelf lamp"].1 == Some(80) && !bridge.shared().busy());
    assert!(s.a.has(|l| l["do"] == "grouped_light") - before < 40);

    // The clock scene.
    let clock = home.scenes.iter().find(|s| s.name == "Natural light").unwrap().id.clone();
    bridge.send(bridge::Cmd::Scene(clock.clone()));
    until("it runs", 5, || s.a.has(|l| l["do"] == "smart_scene" && l["code"] == 200) == 1);
    bridge.send(bridge::Cmd::Watch(bridge::Eyes::Lights));
    wait(3.0);
    let now = bridge.shared();
    assert!(now.home.scenes.iter().find(|s| s.id == clock).unwrap().shown(&now.lights));
}

/// An earlier version has paired a player as a television, and the router has given it another address: it is one device, not two.
#[test]
fn a_player_taken_for_a_television_is_known_again_elsewhere() {
    for (pause, then) in [(5, 8), (12, 12)] {
        let c = rules();
        c.shared().home.devices = vec![Device { cert_sha256: Some("a".into()), pause, takes_part: false, ..Device::new(Role::Tv, Kind::AndroidTv, "10.0.0.7", "Player 4K") }];
        c.shared().states.insert("10.0.0.7".into(), State::Silent);
        let new = Device::new(Role::Player, Kind::Dune, "10.0.0.8", "Player 4K");
        c.sort_in(vec![Found::Device(new.clone())], true, false);
        c.insert(new.clone(), false);
        assert_eq!(c.shared().home.devices, [Device { pause: then, takes_part: false, ..new }]);
    }
}

/// Nobody has put the lamps of a Bridge into rooms: they are there all the same, one by one.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_lamps_without_a_room() {
    let s = build(&[], &["--rooms", "c"], &[], false).quick();
    let bridge = s.cinema.shared().bridges[1].clone();
    let view = || crate::home::View::of(&s.cinema, &AreaName::default(), None, None);
    let (all, view_) = (|| lamps(s.ports[1]), view());
    assert!(view_.rooms.iter().all(|r| r.light.bridge == A));
    assert_eq!(view_.loose.iter().map(|l| (l.name.as_str(), l.bridge.as_str(), l.on, l.dims, l.colours)).collect::<Vec<_>>(),
        [("Fan plug", B, false, false, false), ("Gallery", B, false, true, false), ("Landing", B, true, true, true)]);
    let set = |name: &str, want| {
        let target = view_.loose.iter().find(|l| l.name == name).unwrap().target.clone();
        bridge.send(bridge::Cmd::Set { target, want, moving: false });
    };
    set("Landing", Want::brightness(30));
    set("Fan plug", Want::on(true));
    until("each does what it was told", 5, || all()["Landing"].1 == Some(30) && all()["Fan plug"].0);
    assert!(!all()["Gallery"].0);
    bridge.send(bridge::Cmd::AllOff(None));
    until("all lamps are off", 5, || !all()["Landing"].0);
    until("the page shows it", 10, || view().loose.iter().all(|l| l.on == (l.name == "Fan plug")));

    // Somebody makes a room of them in another app. Here the page is open all the time, and no key is pressed.
    s.cinema.watch(bridge::Eyes::Lights);
    wait(4.0);
    tell(s.ports[1], "/_test/room", json!({}));
    until("the room is there", 30, || view().loose.is_empty() && view().rooms.iter().any(|r| r.light.bridge == B));
}

/// What announces itself like a television is listed as one only until it answers as a player, and then it stays one.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_player_that_answers_late() {
    use std::io::{Read, Write};
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
    let _there = Mock::start(&folder, "python3", "mock_moved.py", &["_androidtvremote2._tcp=127.0.0.6=9"]);
    let (_w, cinema) = first_start();
    cinema.devices_shown(true);
    let is = || cinema.shared().open.iter().find_map(|o| if let Found::Device(d) = &o.what { Some((d.role, d.kind)) } else { None });
    until("it is listed", 20, || is() == Some((Role::Tv, Kind::AndroidTv)));
    let asked = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (door, count) = (std::net::TcpListener::bind("127.0.0.6:80").unwrap(), asked.clone());
    std::thread::spawn(move || {
        for mut guest in door.incoming().flatten() {
            if guest.read(&mut [0; 2048]).is_ok_and(|n| n > 0) {
                count.fetch_add(1, Ordering::Relaxed);
                let body = r#"<command_result><param name="product_name" value="Player 4K"/></command_result>"#;
                let _ = write!(guest, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        }
    });
    until("it is known as a player", 20, || is() == Some((Role::Player, Kind::Dune)));
    let before = asked.load(Ordering::Relaxed);
    wait(9.0);
    assert_eq!((is(), asked.load(Ordering::Relaxed)), (Some((Role::Player, Kind::Dune)), before), "it is not asked again");
}

/// What somebody chooses while the app finds out what a device is stays, and so does its place.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_choice_while_devices_are_asked() {
    let s = stage();
    let player = host(s.ports[5]);
    let of = |s: &Stage| s.cinema.shared().home.devices.iter().find(|d| d.host == player).cloned().unwrap();
    wait(1.0);
    s.tv_.silent(|| {
        s.cinema.edit(|h| {
            let at = h.devices.iter().position(|d| d.host == player).unwrap();
            let old = h.devices.remove(at);
            h.devices.insert(1, Device { role: Role::Tv, kind: Kind::AndroidTv, cert_sha256: Some("a".into()), pause: 5, ..old });
        });
        let _ = s.cinema.poke.send(());
        wait(1.0); // the television before it is being asked, and does not answer
        s.cinema.is_a(&player, Role::Amplifier);
        s.cinema.edit(|h| {
            let at = h.devices.iter().position(|d| d.host == player).unwrap();
            let d = h.devices.remove(at);
            h.devices.insert(0, Device { pause: 20, takes_part: false, ..d });
        });
        let chosen = of(&s);
        assert_eq!(chosen.kind, Kind::AndroidTv, "it is not yet known");
        until("it is known as a player", 40, || of(&s).kind == Kind::Dune);
        assert_eq!(s.cinema.shared().home.devices[0], Device { kind: Kind::Dune, cert_sha256: None, ..chosen });
    });
}

/// A scene that is chosen during the film is what comes after it.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_scene_during_the_film() {
    let s = small();
    s.all(true);
    s.dimmed();
    wait(3.0);
    let bridge = s.cinema.shared().bridges[0].clone();
    let evening = bridge.shared().home.scenes.iter().find(|s| s.name == "Evening").unwrap().id.clone();
    bridge.send(bridge::Cmd::Scene(evening));
    wait(3.0);
    s.all(false);
    wait(8.0);
    let now = s.lamps();
    assert!(["Left bar", "Floor lamp", "Shelf lamp"].iter().all(|n| now[*n].1 == Some(30) && now[*n].2 == Some(447)), "{now:?}");
}

/// There is no Sync Box: television, amplifier and player are the cinema, and the lamps of the chosen rooms are dimmed.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_without_box() {
    let s = stage();
    let kitchen = s.cinema.shared().bridges[0].shared().home.rooms.iter().find(|r| r.name == "Kitchen").unwrap().id.clone();
    s.cinema.edit(|h| {
        h.here = false;
        h.dim.rooms = Some(vec![kitchen]);
    });
    let before = s.lamps();
    let dimmed = || s.lamps()["Kitchen ceiling"].1 == Some(20) && s.lamps()["Kitchen counter"].1 == Some(20);
    s.all(true);
    assert_eq!(s.cinema.shared().note, None, "nobody misses the box");
    assert!(!s.sync());
    until("the kitchen is dimmed", 10, dimmed);
    wait(8.0);
    assert!(dimmed(), "as long as the television is on");
    assert_eq!(s.lamps()["Shelf lamp"], before["Shelf lamp"]);
    s.all(false);
    wait(8.0);
    s.same(&before);
    // Once more, and the television goes off without the app.
    s.all(true);
    until("the kitchen is dimmed", 10, dimmed);
    wait(3.0);
    let tv = s.cinema.shared().home.devices.iter().find(|d| d.role == Role::Tv).unwrap().clone();
    let own = s.cinema.shared().home.identity.clone();
    tv.switch(own.as_ref(), false).unwrap();
    s.cinema.front(false);
    until("the lamps come back", 60, || s.lamps()["Kitchen ceiling"].1 == Some(80));
    wait(3.0);
    s.same(&before);
}

/// The Bridge has forgotten the app, and one click brings it back.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_bridge_forgot() {
    let s = small();
    tell(s.ports[0], "/_test/forget", json!({}));
    // As the window does it all the time.
    let listed = || { s.cinema.notice(None); need(&s.cinema, A) };
    until("the app notices it", 20, || listed() == Some(Need::Forgot));
    assert_eq!(need(&s.cinema, B), None);
    // Called off, it still is to be paired.
    s.cinema.add_all(None);
    until("the button is asked for", 5, || listed() == Some(Need::Now(Step::Button)));
    s.cinema.stop_pairing(Some(A));
    assert_eq!(listed(), Some(Need::Forgot));
    s.cinema.add_all(Some(&[A.to_owned()]));
    until("it is paired again", 60, || listed().is_none());
    until("the rooms are back", 10, || s.cinema.shared().bridges.iter().all(|b| b.shared().phase == bridge::Phase::Ready));
    let shared = s.cinema.shared();
    assert_eq!((shared.bridges.len(), shared.home.bridges.len(), shared.note.clone()), (2, 2, None));
    assert_eq!(shared.home.bridges.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [A, B], "in the same order");
}

/// The lamps around the television were dark, the Bridge lights them after the film, and the app puts them out again.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_dark_evening() {
    let s = small();
    AREA.iter().for_each(|n| s.lamp(json!({"name": n, "on": false})));
    for pause in [2.0, 2.3, 2.6, 2.9] {
        s.box_is(json!({"syncActive": true}));
        s.dimmed();
        wait(pause);
        s.box_is(json!({"syncActive": false}));
        wait(10.0);
        assert!(s.lit().iter().all(|n| !AREA.contains(&n.as_str())), "{pause}: {:?}", s.lit());
    }
}

/// The Bridge forgets the app during the film. The lamps come back after pairing again, although the film is over by then.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_forgot_in_the_film() {
    let s = small();
    let before = s.lamps();
    s.all(true);
    s.dimmed();
    wait(3.0);
    tell(s.ports[0], "/_test/forget", json!({}));
    let listed = || { s.cinema.notice(None); need(&s.cinema, A) };
    until("the app notices it", 20, || listed() == Some(Need::Forgot));
    s.all(false);
    wait(4.0);
    s.cinema.add_all(None);
    until("the button is asked for", 5, || listed() == Some(Need::Now(Step::Button)));
    until("it is paired again", 60, || listed().is_none());
    wait(12.0);
    s.same(&before);
    assert!(!s.cinema.shared().bridges[0].shared().refused, "and nothing is said to be wrong any more");
}

/// The app is closed and opened during the film. A colour that is chosen then stays after it.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_colour_after_a_new_start() {
    let blue = |cinema: &Cinema| {
        let bridge = cinema.shared().bridges[0].clone();
        let ids: Vec<String> = bridge.shared().lights.values().filter(|l| ["Shelf lamp", "Floor lamp"].contains(&l.name.as_str())).map(|l| l.id.clone()).collect();
        assert_eq!(ids.len(), 2);
        ids.into_iter().for_each(|id| bridge.send(bridge::Cmd::Set { target: Target::Lamp(id), want: Want::tone(Tone::Colour(0.66, 1.0)), moving: false }));
        wait(3.0);
        cinema.send(Cmd::All(false));
    };
    let (_, now) = app_gone("20", |_| (), blue);
    for name in ["Shelf lamp", "Floor lamp"] {
        assert!(now[name].2.is_none() && now[name].3.contains("0.13") && now[name].0, "{name}: {:?}", now[name]);
    }
    assert_eq!(now["Shelf lamp"].1, Some(40), "but not as dark as in the film");
}

/// A scene that follows the clock is chosen during the film. Only the Bridge knows what it shows, so it is asked for it once more.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_clock_scene_in_the_film() {
    let s = small();
    s.all(true);
    s.dimmed();
    wait(3.0);
    let bridge = s.cinema.shared().bridges[0].clone();
    let clock = bridge.shared().home.scenes.iter().find(|s| s.name == "Natural light").unwrap().id.clone();
    bridge.send(bridge::Cmd::Scene(clock.clone()));
    let asked = || s.a.has(|l| l["do"] == "smart_scene" && l["code"] == 200);
    until("the Bridge has it", 5, || asked() == 1);
    s.all(false);
    until("it comes back after the film", 15, || asked() == 2);
    wait(3.0);
    let lines = s.a.lines();
    let first = lines.iter().position(|l| l["do"] == "smart_scene").unwrap();
    let ids: Vec<String> = bridge.shared().lights.values().filter(|l| AREA.contains(&l.name.as_str())).map(|l| l.id.clone()).collect();
    let old = lines[first..].iter().filter(|l| l["do"] == "light" && ids.iter().any(|id| l.to_string().contains(id.as_str()))).count();
    assert_eq!(old, 0, "nothing old is written over it");
    // Everything off afterwards: then nothing is marked any more.
    bridge.send(bridge::Cmd::AllOff(None));
    assert!(!bridge.shared().home.scenes.iter().any(|s| s.id == clock && s.shown(&Default::default())));
}

/// A film without the Sync Box is on when the box gets its power and starts sync by itself or by the button.
fn box_comes_later(room: &str, by_button: bool) {
    let s = small();
    let id = s.cinema.shared().bridges[0].shared().home.rooms.iter().find(|r| r.name == room).unwrap().id.clone();
    s.cinema.edit(|h| {
        h.here = false;
        h.dim.rooms = Some(vec![id]);
    });
    let before = s.lamps();
    s.cinema.send(Cmd::All(true)); // done at once, because nothing has to be switched
    let one = if room == "Kitchen" { "Kitchen ceiling" } else { "Shelf lamp" };
    until("the room is dimmed", 15, || s.lamps()[one].1 == Some(20));
    wait(1.0); // no longer: without any other device the film counts as over after three seconds here
    s.cinema.edit(|h| h.here = true);
    if by_button { s.all(true) } else { s.box_is(json!({"syncActive": true})) }
    until("sync runs", 10, || s.sync());
    wait(6.0);
    s.all(false);
    wait(12.0);
    s.same(&before);
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_box_comes_later() {
    box_comes_later("Kitchen", false);
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_box_comes_later_by_button() {
    box_comes_later("Living room", true);
}

/// The app is opened again during the film while the box is silent for a while. The film goes on, so the lamps stay dark.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_new_start_with_a_silent_box() {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
    let base: u16 = std::env::var("CONTROL_8K_PORTS").unwrap().parse().unwrap();
    let mut first = Command::new(std::env::current_exe().unwrap());
    assert!(first.args(["--ignored", "--exact", "--nocapture", "cinema::tests::half_a_film"]).status().unwrap().success());
    let devices = std::fs::read_to_string(folder.join("devices")).unwrap();
    let the_box = devices.split(' ').next_back().unwrap();
    let signal = |name: &str, ids: Vec<&str>| Command::new("kill").args(["-s", name]).args(ids).status().unwrap();
    signal("STOP", vec![the_box]);
    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    cinema.edit(|h| h.here = false); // the window finds no box
    wait(4.0);
    let silent = lamps(base)["Shelf lamp"].1;
    signal("CONT", vec![the_box]);
    until("the box is there", 30, || worker.shared().phase == Phase::Ready);
    cinema.edit(|h| h.here = true);
    wait(5.0);
    let there = lamps(base)["Shelf lamp"].1;
    cinema.send(Cmd::All(false));
    wait(12.0);
    let now = lamps(base);
    signal("TERM", devices.split(' ').collect());
    assert_eq!((silent, there), (Some(20), Some(20)));
    assert_eq!(format!("{now:?}"), std::fs::read_to_string(folder.join("before.txt")).unwrap(), "as before the film");
}

/// The television does not know the app any more. Amplifier and player are on, so the film goes on without its answer.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_television_refuses() {
    let s = stage();
    let kitchen = s.cinema.shared().bridges[0].shared().home.rooms.iter().find(|r| r.name == "Kitchen").unwrap().id.clone();
    s.cinema.edit(|h| {
        h.here = false;
        h.dim.rooms = Some(vec![kitchen]);
        h.devices.iter_mut().filter(|d| d.role == Role::Tv).for_each(|d| d.cert_sha256 = Some("00".repeat(32)));
    });
    let before = s.lamps();
    let dimmed = || s.lamps()["Kitchen ceiling"].1 == Some(20);
    s.all(true);
    assert!(matches!(s.cinema.shared().note, Some(Note::NotPaired(_))));
    s.cinema.notice(None);
    assert_eq!(need(&s.cinema, &host(s.ports[2])), Some(Need::Forgot), "and it is to be paired once more");
    until("the kitchen is dimmed", 10, dimmed);
    s.cinema.front(true);
    wait(GONE.as_secs_f32() + 5.0);
    assert!(dimmed(), "the film goes on");
    s.all(false);
    wait(8.0);
    s.same(&before);
}

fn scene(bridge: &bridge::Handle, name: &str) {
    let id = bridge.shared().home.scenes.iter().find(|s| s.name == name).unwrap().id.clone();
    bridge.send(bridge::Cmd::Scene(id));
    wait(3.0);
}

/// A scene that follows the clock, then sync ends elsewhere and somebody switches the lamps around the television off at the wall.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_clock_scene_and_the_wall() {
    let s = small();
    s.box_is(json!({"syncActive": true}));
    s.dimmed();
    wait(3.0);
    scene(&s.cinema.shared().bridges[0].clone(), "Natural light");
    s.box_is(json!({"syncActive": false}));
    until("the film may be over", 10, || s.cinema.shared().ending);
    wait(1.3);
    AREA.iter().for_each(|n| s.lamp(json!({"name": n, "on": false})));
    wait(12.0);
    assert!(s.lit().iter().all(|n| !AREA.contains(&n.as_str())), "{:?}", s.lit());
}

/// A scene that follows the clock, then one of its lamps is set by itself: both count after the film.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_clock_scene_and_a_lamp() {
    let s = small();
    s.all(true);
    s.dimmed();
    wait(3.0);
    let bridge = s.cinema.shared().bridges[0].clone();
    scene(&bridge, "Natural light");
    let shelf = bridge.shared().lights.values().find(|l| l.name == "Shelf lamp").unwrap().id.clone();
    bridge.send(bridge::Cmd::Set { target: Target::Lamp(shelf), want: Want::brightness(55), moving: false });
    wait(3.0);
    s.all(false);
    wait(9.0);
    let now = s.lamps();
    assert_eq!((now["Left bar"].1, now["Floor lamp"].1, now["Floor lamp"].2), (Some(77), Some(77), Some(250)), "the scene: {now:?}");
    assert_eq!(now["Shelf lamp"].1, Some(55), "the lamp of its own");
}

/// The box starts sync while the lamps are still on their way down.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_box_comes_while_it_gets_dark() {
    let s = small();
    let before = s.lamps();
    let id = s.cinema.shared().bridges[0].shared().home.rooms.iter().find(|r| r.name == "Living room").unwrap().id.clone();
    s.cinema.edit(|h| {
        h.here = false;
        h.dim.rooms = Some(vec![id]);
    });
    s.cinema.send(Cmd::All(true));
    until("it gets dark", 5, || s.a.has(|l| l["do"] == "light" && l.to_string().contains("dimming")) > 0);
    s.box_is(json!({"syncActive": true}));
    until("sync runs", 10, || s.sync());
    s.cinema.edit(|h| h.here = true);
    wait(8.0);
    s.all(false);
    wait(10.0);
    s.same(&before);
}

/// Half a film without the Sync Box, for the test below; in a process of its own that ends in the middle.
#[test]
#[ignore = "started by another test"]
fn half_a_film_without_box() {
    let s = stage();
    let kitchen = s.cinema.shared().bridges[0].shared().home.rooms.iter().find(|r| r.name == "Kitchen").unwrap().id.clone();
    s.cinema.edit(|h| {
        h.here = false;
        h.dim.rooms = Some(vec![kitchen]);
    });
    s.all(true);
    until("the kitchen is dimmed", 15, || s.lamps()["Kitchen ceiling"].1 == Some(20));
    wait(3.0);
    std::fs::write(s.folder.join("devices"), [&s.a, &s.b, &s.tv_, &s.av].map(|m| m.child.id().to_string()).join(" ")).unwrap();
    std::process::exit(0); // the made-up devices stay
}

/// The app was closed during a film without the Sync Box. The television is off by now, only the amplifier still plays: the film is over.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_new_start_with_music() {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
    let base: u16 = std::env::var("CONTROL_8K_PORTS").unwrap().parse().unwrap();
    let mut first = Command::new(std::env::current_exe().unwrap());
    assert!(first.args(["--ignored", "--exact", "--nocapture", "cinema::tests::half_a_film_without_box"]).status().unwrap().success());
    let home = config::load_home().0;
    home.devices.iter().find(|d| d.role == Role::Tv).unwrap().switch(home.identity.as_ref(), false).unwrap();
    wait(4.0);
    let cinema = start(worker::start(|| ()), || ());
    cinema.front(true);
    wait(8.0);
    let now = lamps(base)["Kitchen ceiling"].1;
    let devices = std::fs::read_to_string(folder.join("devices")).unwrap();
    let _ = Command::new("kill").args(devices.split(' ')).status();
    assert_eq!(now, Some(80));
}

fn kept(folder: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(folder.join("control_8k").join(name)).unwrap_or_default()
}

/// Two windows of the app are open. Whatever one of them pairs, changes or removes, the other one never undoes.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_two_windows() {
    let s = small();
    let other = start(s.worker.clone(), || ());
    other.watch(bridge::Eyes::Lights);
    until("the other window has both Bridges", 10, || other.shared().bridges.iter().filter(|b| b.shared().phase == bridge::Phase::Ready).count() == 2);
    // One takes in an amplifier and removes a Bridge; the other one knows nothing of it and changes something else.
    let found = devices::identify(&host(s.ports[3])).0.into_iter().find(|f| matches!(f, Found::Device(d) if d.role == Role::Amplifier)).unwrap();
    let had = s.cinema.shared().home.devices.len();
    s.cinema.add(found);
    until("it is taken in", 5, || s.cinema.shared().home.devices.len() == had + 1);
    s.cinema.remove_bridge(B);
    other.edit(|h| h.dim.level = 45);
    let (home, ..) = config::load_home();
    assert_eq!((home.bridges.len(), home.devices.len(), home.dim.level), (1, had + 1, 45));
    assert_eq!(other.shared().bridges.len(), 1, "its lamps are gone there too");
    // Paired again in one window, it comes back in the other one as soon as somebody looks there.
    s.cinema.add(devices::identify(&host(s.ports[1])).0.into_iter().find(|f| matches!(f, Found::Bridge { .. })).unwrap());
    until("the Bridge is paired", 20, || s.cinema.shared().open.is_empty());
    assert!(!s.cinema.shared().home.hidden.contains(&B.to_owned()), "it is wanted again");
    other.front(false);
    other.front(true);
    until("it is there too", 10, || other.shared().bridges.iter().filter(|b| b.shared().phase == bridge::Phase::Ready).count() == 2);
    // It knows that somebody looks at the lamps, so a wall switch is seen soon.
    wait(3.0); // the first readings follow each other closely
    tell(s.ports[1], "/_test/light", json!({"name": "Bed left", "on": false}));
    until("the wall switch is seen", 5, || other.shared().bridges.iter().any(|b| b.shared().lights.values().any(|l| l.name == "Bed left" && !l.on)));
    assert_eq!(kept(&s.folder, "home.json"), kept(&s.folder, "home-copy.json"));
    // Both take in the same devices: there is still only one of each.
    for cinema in [&s.cinema, &other] {
        cinema.add(devices::identify(&host(s.ports[3])).0.into_iter().find(|f| matches!(f, Found::Device(d) if d.role == Role::Amplifier)).unwrap());
        cinema.add(Found::Bridge { about: About { name: "Bridge B".into(), id: "001788FFFE000002".into() }, host: host(s.ports[1]) });
        until("the Bridge is paired", 20, || cinema.shared().open.is_empty());
    }
    let (home, ..) = config::load_home();
    assert_eq!((home.bridges.len(), home.devices.len(), other.shared().bridges.len()), (2, had + 1, 2));
    // One has written something that the other one has not seen yet, and there the Bridge is removed: it stays away.
    s.cinema.edit(|h| h.dim.level = 50);
    other.remove_bridge("001788FFFE000002");
    assert_eq!(other.shared().bridges.len(), 1);
    // The app is removed with its settings while the windows are open. Nothing brings the keys back.
    assert!(!config::forget().unwrap());
    s.cinema.edit(|h| h.recent = vec!["scene".into()]);
    assert_eq!((config::load_home().0.bridges.len(), s.cinema.shared().bridges.len()), (0, 0));
    assert!(!kept(&s.folder, "home.json").contains("key") && !config::has_box());
}

/// The box has forgotten the app, and one of two windows pairs anew. The other one goes on with that, also one that was not paired at all.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_two_windows_and_the_box() {
    let s = small();
    let good = config::load().unwrap();
    config::save(&config::Config { token: "old".into(), ..good.clone() }).unwrap();
    let forgotten = worker::start(|| ());
    until("it is forgotten", 10, || forgotten.shared().phase == Phase::Forgotten);
    wait(3.0);
    config::save(&good).unwrap();
    until("it goes on", 10, || forgotten.shared().phase == Phase::Ready);
    for name in ["config.json", "config-copy.json"] {
        std::fs::remove_file(s.folder.join("control_8k").join(name)).unwrap();
    }
    let without = worker::start(|| ());
    until("nothing is paired", 5, || without.shared().phase == Phase::NotPaired);
    wait(3.0);
    config::save(&good).unwrap();
    until("it goes on too", 10, || without.shared().phase == Phase::Ready);
}

/// One window waits for the box at an address where it is no more. Another box is paired in the other window, then the first box turns up elsewhere: the new pairing stays.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_a_waiting_window_keeps_the_new_pairing() {
    let s = small();
    let good = config::load().unwrap();
    config::save(&config::Config { host: "127.0.0.1:9".into(), ..good }).unwrap();
    let other = worker::start(|| ());
    until("silent", 10, || matches!(other.shared().phase, Phase::Failed(_)));
    let port = s.ports[6] + 1;
    let _second = Mock::start(&s.folder, "python3", "mock_av.py", &["--box", &port.to_string()]);
    let _moved = Mock::start(&s.folder, "python3", "mock_moved.py", &[&format!("_huesync._tcp=127.0.0.2={}", s.ports[6])]);
    s.cinema.add(Found::SyncBox { host: host(port) });
    until("paired with the new box", 20, || config::load().unwrap().host == host(port) && s.worker.shared().phase == Phase::Ready);
    let new = config::load().unwrap();
    until("the other window follows", 10, || other.shared().phase == Phase::Ready);
    wait(25.0);
    let now = config::load().unwrap();
    assert_eq!((now.host, now.cert_sha256), (new.host, new.cert_sha256));
}

/// The files are damaged while the app is closed.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_new_start_with_damaged_files() {
    let s = small();
    let folder = s.folder.join("control_8k");
    let good = ["home.json", "config.json"].map(|n| kept(&s.folder, n));
    let again = || {
        let worker = worker::start(|| ());
        (start(worker.clone(), || ()), worker)
    };
    for bad in ["", "{\"bridges\": [{\"id", "\0\0\0\0"] {
        for name in ["home.json", "config.json"] {
            std::fs::write(folder.join(name), bad).unwrap();
        }
        let (cinema, worker) = again();
        until("everything is there again without pairing", 15, || worker.shared().phase == Phase::Ready && cinema.shared().bridges.iter().filter(|b| b.shared().phase == bridge::Phase::Ready).count() == 2);
        assert!(cinema.shared().note.is_none() && worker.shared().note.is_none());
        assert_eq!(["home.json", "config.json"].map(|n| kept(&s.folder, n)), good, "and the damage is repaired");
    }
    // Both files at once: that cannot be helped, but it is said, and nothing is thrown away.
    for name in ["home", "config"] {
        std::fs::write(folder.join(format!("{name}.json")), "half").unwrap();
        std::fs::write(folder.join(format!("{name}-copy.json")), "").unwrap();
    }
    let (cinema, worker) = again();
    until("it is said", 5, || worker.shared().phase == Phase::NotPaired && worker.shared().note == Some(Note::Damaged));
    assert_eq!(cinema.shared().note, Some(Note::Damaged));
    assert_eq!(cinema.shared().bridges.len(), 0);
    cinema.edit(|h| h.dim.level = 45);
    assert_eq!(["home", "config"].map(|n| kept(&s.folder, &format!("{n}-damaged.json"))), ["half", "half"]);
    // The next start has nothing to complain about any more.
    let (cinema, worker) = again();
    until("nothing is paired", 5, || worker.shared().phase == Phase::NotPaired);
    assert!(cinema.shared().note.is_none() && worker.shared().note.is_none() && cinema.shared().home.dim.level == 45);
}

/// The router has given box and Bridge other addresses while the app was closed. They are found by their certificates.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_new_start_at_other_addresses() {
    let s = small();
    let of = |kind: &str, last: u8, port: u16| format!("{kind}=127.0.0.{last}={port}");
    // Another box and another Bridge answer too. Neither of them may get a key.
    let _moved = Mock::start(&s.folder, "python3", "mock_moved.py", &[&of("_huesync._tcp", 4, s.ports[1]), &of("_huesync._tcp", 2, s.ports[6]), &of("_hue._tcp", 5, s.ports[1]), &of("_hue._tcp", 3, s.ports[0])]);
    let mut c = config::load().unwrap();
    assert!(c.cert_sha256.is_some());
    c.host = "127.0.0.1:9".into();
    config::save(&c).unwrap();
    s.cinema.edit(|h| {
        h.bridges.retain(|b| b.name == "Bridge A");
        h.bridges[0].host = "127.0.0.1:9".into();
    });
    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    until("both are found", 60, || worker.shared().phase == Phase::Ready && cinema.shared().bridges[0].shared().phase == bridge::Phase::Ready);
    assert_eq!(config::load().unwrap().host, "127.0.0.2");
    assert_eq!(config::load_home().0.bridges[0].host, "127.0.0.3");
    assert_eq!(s.b.has(|l| l["do"] == "stranger"), 0, "the other one was never asked with a key");
    // The made-up Bridge does write such a thing down.
    let _ = crate::api::Client::new(&host(s.ports[1]), Some("made-up".into()), None).status();
    assert_eq!(s.b.has(|l| l["do"] == "stranger"), 1);
}

/// The app in an empty home folder of its own, as on another computer.
fn first_start() -> (worker::Handle, Cinema) {
    config::forget().ok();
    let worker = worker::start(|| ());
    until("nothing is paired", 5, || worker.shared().phase == Phase::NotPaired);
    (worker.clone(), start(worker, || ()))
}

/// The first start: everything in the home network is listed without a search, and one press pairs with all of it at the same time.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_first_start() {
    let s = small();
    let of = |kind: &str, last: u8, port: u16| format!("{kind}=127.0.0.{last}={port}");
    let at_home = || Mock::start(&s.folder, "python3", "mock_moved.py", &[&of("_huesync._tcp", 2, s.ports[6]), &of("_hue._tcp", 3, s.ports[0]), &of("_hue._tcp", 5, s.ports[1])]);
    let moved = at_home();
    let (worker, cinema) = first_start();
    let ids = || cinema.shared().open.iter().map(|o| o.what.id().to_owned()).collect::<std::collections::BTreeSet<_>>();
    let everything = std::collections::BTreeSet::from(["127.0.0.2".to_owned(), A.into(), B.into()]);
    until("all three are listed", 20, || ids() == everything);
    assert_eq!(cinema.shared().search, Search::Never, "nobody has asked everybody");
    // One is not wanted. It does not come back by itself, but whoever searches finds it.
    cinema.devices_shown(true);
    cinema.hide(B);
    wait(9.0);
    assert_eq!((ids().len(), need(&cinema, B)), (2, None));
    cinema.search(Some("127.0.0.5".into()));
    until("it is there again", 20, || cinema.shared().search == Search::Done);
    assert_eq!(ids(), everything);
    until("it announces itself too", 10, || cinema.shared().open.iter().all(|o| o.announced));
    // The pages for every day were asked to say nothing. That holds until it is paired.
    cinema.be_quiet(vec![A.into(), B.into()]);
    cinema.be_quiet(vec![A.into()]);
    assert_eq!(cinema.shared().home.quiet.len(), 2);
    // Everything waits at the same time. Calling one off leaves the others alone.
    cinema.add_all(None);
    until("all are being paired", 5, || cinema.shared().open.iter().all(|o| o.waits() || o.state == Need::Done));
    cinema.stop_pairing(Some(B));
    assert_eq!(need(&cinema, B), Some(Need::New));
    until("the others are done", 20, || need(&cinema, A) == Some(Need::Done) && need(&cinema, "127.0.0.2") == Some(Need::Done));
    until("the box is there", 10, || worker.shared().phase == Phase::Ready);
    assert_eq!((need(&cinema, B), ids().len()), (Some(Need::New), 3), "what is done stays in its place");
    assert_eq!(cinema.shared().home.quiet, [B]);
    // The page is left: only what is still open stays.
    cinema.devices_shown(false);
    assert_eq!((ids(), cinema.shared().search), (std::collections::BTreeSet::from([B.to_owned()]), Search::Never));
    // Nobody answers there any more, for example because the phone is in another home now.
    drop(moved);
    wait(3.0); // for a look that is under way
    cinema.shared().open[0].seen -= Duration::from_secs(60);
    cinema.front(false);
    cinema.front(true);
    until("it is not offered any more", 20, || ids().is_empty());
    // Home again, and a new start: everything is there.
    let _moved = at_home();
    let again = start(worker::start(|| ()), || ());
    until("its lamps are there", 10, || again.shared().bridges.iter().any(|b| b.shared().phase == bridge::Phase::Ready));
    assert_eq!(again.shared().home.bridges.len(), 1);
}

/// Pairing that does not work changes nothing about what is paired.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_pairing_fails() {
    let s = small();
    let before = config::load().unwrap();
    let (nobody, strange) = ("127.0.0.1:9", Found::Bridge { about: About { name: "Bridge C".into(), id: "001788FFFE000003".into() }, host: "127.0.0.1:9".into() });
    s.cinema.devices_shown(true);
    s.cinema.add(Found::SyncBox { host: nobody.into() });
    s.cinema.add(strange.clone());
    until("it is said", 15, || need(&s.cinema, nobody) == Some(Need::Missed) && need(&s.cinema, strange.id()) == Some(Need::Missed));
    let now = config::load().unwrap();
    assert_eq!((now.host, now.token, s.worker.shared().phase.clone(), s.cinema.shared().home.bridges.len()), (before.host, before.token, Phase::Ready, 2));
    // The page is left before it has failed: the same is offered as before.
    s.cinema.add(strange.clone());
    s.cinema.devices_shown(false);
    until("it is offered again", 15, || need(&s.cinema, strange.id()) == Some(Need::New));
    // One that refuses for good is not asked for five minutes.
    let start = Instant::now();
    let made: Option<()> = button(&AtomicBool::new(false), || (), || Err(Error::Refused("no".into())));
    assert!(made.is_none() && start.elapsed() < Duration::from_secs(1));
}

/// A guest brings a television with the same name while the own one is silent. Only the own one may take the place, at whatever address.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_television_of_a_guest() {
    let s = stage();
    let port = s.ports[6] + 1;
    let _guest = Mock::start(&s.folder, "uv", "mock_tv.py", &[&port.to_string(), "--off"]);
    let own = || s.cinema.shared().home.devices.iter().find(|d| d.role == Role::Tv).unwrap().host.clone();
    let tv = |host: &str| Found::Device(Device::new(Role::Tv, Kind::AndroidTv, host, "TV"));
    let before = own();
    s.cinema.shared().states.insert(before.clone(), State::Silent);
    s.cinema.sort_in(vec![tv(&host(port))], false, false);
    assert_eq!((own(), need(&s.cinema, &host(port))), (before, Some(Need::New)));
    // The own one has got another address.
    let _moved = Mock::start(&s.folder, "python3", "mock_moved.py", &[&format!("_none._tcp=127.0.0.2={}", s.ports[2])]);
    let new = "127.0.0.2:443".to_owned();
    s.cinema.sort_in(vec![tv(&new)], false, false);
    assert_eq!((own(), need(&s.cinema, &new)), (new.clone(), None));
    // Back again, and now another one of this name is at the address it had.
    let first = host(s.ports[2]);
    s.cinema.sort_in(vec![tv(&first), tv(&new)], true, false);
    assert_eq!(own(), first);
    s.cinema.shared().open.retain(|o| o.what.host() != new);
    // Two of them cannot show a code at the same time, and one press does not choose between them.
    s.cinema.add_all(None);
    until("the guest is asked, it is the only one", 40, || matches!(need(&s.cinema, &host(port)), Some(Need::Now(Step::Code { .. }))));
    s.cinema.stop_pairing(None);
    s.cinema.sort_in(vec![tv(&host(port)), Found::Device(Device::new(Role::Tv, Kind::AndroidTv, "127.0.0.1:9", "Third"))], true, false);
    s.cinema.add_all(None);
    assert!(s.cinema.shared().open.iter().all(|o| o.state == Need::New));
}

/// An amplifier that is taken out does not come back by itself, and one that is taken in again keeps its pause and its place.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_taken_out() {
    let s = stage();
    let amplifier = host(s.ports[3]);
    let find = || devices::identify(&amplifier).0.into_iter().find(|f| matches!(f, Found::Device(d) if d.role == Role::Amplifier)).unwrap();
    let there = || s.cinema.shared().home.devices.iter().position(|d| d.host == amplifier);
    s.cinema.edit(|h| {
        let last = h.devices.len() - 1;
        let at = h.devices.iter().position(|d| d.host == amplifier).unwrap();
        (h.devices[at].pause, h.devices[at].takes_part) = (11, false);
        h.devices.swap(at, last);
    });
    let place = there();
    s.cinema.add(find());
    until("it is taken in once more", 5, || s.cinema.shared().open.is_empty());
    assert_eq!(there(), place);
    let kept = s.cinema.shared().home.devices[place.unwrap()].clone();
    assert_eq!((kept.pause, kept.takes_part), (11, false));
    s.cinema.remove(&amplifier);
    s.cinema.sort_in(vec![find()], false, false);
    assert_eq!((there(), need(&s.cinema, &amplifier)), (None, None));
    s.cinema.search(Some(amplifier.clone()));
    until("whoever searches finds it", 20, || need(&s.cinema, &amplifier) == Some(Need::New));
}

/// A cinema without any thread, for the rules alone. Nothing is asked in the network.
fn rules() -> Cinema {
    demo()
}

fn found_bridge(id: &str, host: &str) -> Found {
    Found::Bridge { about: About { name: id.into(), id: id.into() }, host: host.into() }
}

fn device(kind: Kind, host: &str) -> Device {
    let role = match kind {
        Kind::AndroidTv => Role::Tv,
        Kind::Dune => Role::Player,
        _ => Role::Amplifier,
    };
    Device::new(role, kind, host, &format!("{kind:?}"))
}

#[test]
fn one_press_leaves_the_television_of_a_guest_alone() {
    let c = rules();
    c.shared().home.devices.push(device(Kind::AndroidTv, "own.invalid"));
    c.shows(Found::Device(device(Kind::AndroidTv, "guest.invalid")), Need::New);
    c.lists(Need::New);
    c.add_all(None);
    assert_eq!(need(&c, "guest.invalid"), Some(Need::New));
    assert!(matches!(need(&c, "a"), Some(Need::Now(_))));
    // Two televisions never show a code at the same time.
    c.shows(Found::Device(device(Kind::AndroidTv, "127.0.0.1:9")), Need::Now(Step::Preparing));
    c.add(Found::Device(device(Kind::AndroidTv, "guest.invalid")));
    assert_eq!(need(&c, "127.0.0.1:9"), Some(Need::New));
    c.stop_pairing(None);
}

/// A second Sync Box is offered only while the paired one is gone.
#[test]
fn one_box_is_enough() {
    let c = rules();
    let other = || vec![Found::SyncBox { host: "10.0.0.8".into() }];
    c.sync_box.shared().host = Some("10.0.0.7".into());
    c.sort_in(other(), false, false);
    assert!(c.shared().open.is_empty());
    c.sync_box.shared().gone = true;
    c.sort_in(other(), false, false);
    c.notice(None);
    assert_eq!(need(&c, "10.0.0.8"), Some(Need::New));
    // The own one is there again: nobody looks around in this moment, and the line goes all the same.
    c.sync_box.shared().gone = false;
    c.notice(None);
    assert_eq!(need(&c, "10.0.0.8"), None);
}

#[test]
fn what_forgot_the_app_is_listed_until_it_knows_it_again() {
    let c = rules();
    c.notice(Some("box".into()));
    assert_eq!(need(&c, "box"), Some(Need::Forgot));
    c.notice(None);
    assert!(c.shared().open.is_empty());
    // Also when somebody has tried to pair it in between, at the address that it has no more.
    c.notice(Some("box".into()));
    c.shared().open[0].state = Need::Missed;
    c.notice(Some("box".into()));
    assert_eq!(need(&c, "box"), Some(Need::Missed));
    c.notice(None);
    assert!(c.shared().open.is_empty());
}

/// One answer that is lost, after the phone was in the pocket for a long time, makes nothing vanish.
#[test]
fn what_announces_itself_is_missed_only_after_several_looks() {
    let c = rules();
    c.sort_in(vec![found_bridge("a", "10.0.0.8")], false, false);
    c.shared().open[0].seen = SystemTime::now() - Duration::from_secs(960);
    c.sort_in(vec![], false, false);
    c.sort_in(vec![], false, false);
    assert_eq!(need(&c, "a"), Some(Need::New));
    c.sort_in(vec![], false, false);
    assert_eq!(need(&c, "a"), None);
}

/// A Bridge that nobody wants is remembered as it was found, so that a look does not ask it again.
#[test]
fn what_is_not_wanted_is_left_alone() {
    let c = rules();
    c.shared().home.hidden.push("a".into());
    for _ in 0..3 {
        c.sort_in(vec![found_bridge("a", "10.0.0.8")], false, false);
    }
    let s = c.shared();
    assert_eq!((s.open.len(), &s.unwanted[..]), (0, &[found_bridge("a", "10.0.0.8")][..]));
}

/// Nothing proves that an amplifier of the same name is the own one. So it never takes its place by itself.
#[test]
fn an_amplifier_of_the_same_name_takes_no_place_by_itself() {
    let c = rules();
    let own = || Device { pause: 11, takes_part: false, ..device(Kind::Lyngdorf, "10.0.0.7") };
    let there = |c: &Cinema| c.shared().home.devices.iter().map(|d| (d.host.clone(), d.pause, d.takes_part)).collect::<Vec<_>>();
    let other = Found::Device(device(Kind::Lyngdorf, "10.0.0.8"));
    c.shared().home.devices = vec![own()];
    c.shared().states.insert("10.0.0.7".into(), State::Silent);
    c.sort_in(vec![other.clone()], false, false);
    assert_eq!((there(&c), need(&c, "10.0.0.8")), (vec![("10.0.0.7".into(), 11, false)], Some(Need::New)));
    // Whoever pairs it has decided: it is the same one at another address, and keeps its place.
    c.insert(device(Kind::Lyngdorf, "10.0.0.8"), false);
    assert_eq!(there(&c), [("10.0.0.8".into(), 11, false)]);
    // The own one is only busy: it announces itself, so there are two.
    c.shared().home.devices = vec![own()];
    c.shared().there = vec![says("_slactrl._tcp", 7), says("_slactrl._tcp", 8)];
    c.sort_in(vec![other], true, false);
    assert_eq!(there(&c).len(), 1);
    c.insert(device(Kind::Lyngdorf, "10.0.0.8"), false);
    assert_eq!(there(&c), [("10.0.0.7".into(), 11, false), ("10.0.0.8".into(), device(Kind::Lyngdorf, "").pause, true)]);
}

fn says(kind: &str, at: u8) -> Service {
    Service { ip: [10, 0, 0, at].into(), kind: kind.into(), name: "Any".into() }
}

/// After a new start of the router somebody else may have the old address of a device.
#[test]
fn who_has_the_old_address_now_does_not_matter() {
    let c = rules();
    let own = || Device { pause: 11, ..device(Kind::Lyngdorf, "10.0.0.7") };
    let new = || device(Kind::Lyngdorf, "10.0.0.8");
    let there = |c: &Cinema| c.shared().home.devices.iter().map(|d| (d.host.clone(), d.pause)).collect::<Vec<_>>();
    c.shared().home.devices = vec![own()];
    c.shared().states.insert("10.0.0.7".into(), State::Silent);
    c.shared().there = vec![says("_hue._tcp", 7), says("_slactrl._tcp", 8)];
    c.insert(new(), false);
    assert_eq!(there(&c), [("10.0.0.8".into(), 11)]);
    c.shared().home.devices = vec![own()];
    c.sort_in(vec![Found::Device(new())], true, false);
    assert_eq!(there(&c), [("10.0.0.8".into(), 11)]);
}

/// The router has given two devices each other's address.
#[test]
fn a_search_finds_devices_that_have_changed_places() {
    let c = rules();
    let at = |kind, host: &str| Found::Device(device(kind, host));
    c.shared().home.devices = vec![device(Kind::Denon, "10.0.0.1"), device(Kind::Dune, "10.0.0.2")];
    // Only one of them has answered: no address for two.
    c.sort_in(vec![at(Kind::Denon, "10.0.0.2")], true, false);
    assert_eq!(c.shared().home.devices[0].host, "10.0.0.1");
    c.sort_in(vec![at(Kind::Denon, "10.0.0.2"), at(Kind::Dune, "10.0.0.1")], true, false);
    let s = c.shared();
    assert_eq!((s.home.devices.iter().map(|d| d.host.as_str()).collect::<Vec<_>>(), s.open.len()), (vec!["10.0.0.2", "10.0.0.1"], 0));
}

/// It was listed as new before the app knew that it is the own one at another address.
#[test]
fn what_is_paired_is_not_new() {
    let c = rules();
    c.shows(Found::Device(device(Kind::AndroidTv, "10.0.0.2")), Need::New);
    c.shared().home.devices = vec![device(Kind::AndroidTv, "10.0.0.2")];
    c.sort_in(vec![], false, false);
    assert!(c.shared().open.is_empty());
}

/// The paired box is silent, and another one is paired. As soon as the window says so it is kept, though the thread still waits for the old one.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_another_box() {
    let s = small();
    let port = s.ports[6] + 1;
    let _second = Mock::start(&s.folder, "python3", "mock_av.py", &["--box", &port.to_string()]);
    s.av.silent(|| {
        wait(1.5);
        s.cinema.devices_shown(true);
        s.cinema.add(Found::SyncBox { host: host(port) });
        until("it is paired", 20, || need(&s.cinema, &host(port)) == Some(Need::Done));
        assert_eq!(config::load().unwrap().host, host(port));
        until("it answers", 30, || { let w = s.worker.shared(); w.phase == Phase::Ready && w.host.as_deref() == Some(&host(port)) });
    });
}

/// Another Bridge stands at the address of the old one: pairing with it lets it take the place, and nobody asks for the old one any more.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_another_bridge_at_the_same_address() {
    let mut s = small();
    s.a.signal("TERM");
    let _ = s.a.child.wait();
    s.a = Mock::start(&s.folder, "python3", "mock_bridge.py", &[&s.ports[0].to_string(), "--id", "001788FFFE0000AA", "--name", "New"]);
    s.cinema.devices_shown(true);
    until("the old one is missed", 30, || { s.cinema.notice(None); need(&s.cinema, A) == Some(Need::Forgot) });
    s.cinema.add_all(Some(&[A.into()]));
    until("the new one is paired", 20, || need(&s.cinema, "001788FFFE0000AA") == Some(Need::Done));
    s.cinema.notice(None);
    assert_eq!(need(&s.cinema, A), None);
    let ids: Vec<String> = s.cinema.shared().home.bridges.iter().map(|b| b.id.clone()).collect();
    assert_eq!(ids, [B, "001788FFFE0000AA"]);
    assert_eq!(s.cinema.shared().bridges.len(), 2);
}

/// The router has given two Bridges each other's address, and somebody pairs both again before the app has found them there. Both stay.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_two_bridges_have_changed_places() {
    let s = small();
    let [a, b] = [host(s.ports[0]), host(s.ports[1])];
    let line = |id: &str, host: &str| Found::Bridge { about: About { name: id.into(), id: id.into() }, host: host.into() };
    let kept = || {
        let mut all: Vec<_> = s.cinema.shared().home.bridges.iter().map(|b| (b.id.clone(), b.host.clone())).collect();
        all.sort();
        all
    };
    s.cinema.devices_shown(true);
    // Once with the old addresses in the settings, once when the app has found them already and only the lines are old.
    for old in [true, false] {
        if old {
            s.cinema.edit(|h| h.bridges.iter_mut().for_each(|x| x.host = if x.id == A { b.clone() } else { a.clone() }));
        }
        s.ports[..2].iter().for_each(|port| tell(*port, "/_test/forget", json!({})));
        s.cinema.shared().open.clear();
        s.cinema.add(line(A, &b));
        s.cinema.add(line(B, &a));
        until("both are paired", 20, || s.cinema.shared().open.iter().filter(|o| o.state == Need::Done).count() == 2);
        assert_eq!(kept(), [(A.to_owned(), a.clone()), (B.to_owned(), b.clone())]);
        until("both answer", 20, || {
            let s = s.cinema.shared();
            s.bridges.len() == 2 && s.bridges.iter().all(|b| b.shared().phase == bridge::Phase::Ready)
        });
    }
}

/// The end of the cable here, as mock_moved.py --home has made it.
fn wifi(lines: &[&str]) {
    for l in lines {
        assert!(Command::new("ip").args(l.split(' ')).status().unwrap().success(), "ip {l}");
    }
}

/// A phone that goes from the Wi-Fi at home to that for guests and back, with real addresses.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_wrong_network() {
    let s = small();
    let of = |kind: &str, last: u8, port: u16| format!("{kind}=10.9.1.{last}={port}");
    let _home = Mock::start(&s.folder, "python3", "mock_moved.py", &["--home", &of("_huesync._tcp", 2, s.ports[6]), &of("_hue._tcp", 3, s.ports[0])]);
    let at_home = ["address flush dev wifi", "address add 10.9.1.77/24 dev wifi", "route replace 224.0.0.0/4 dev wifi"];
    let guest = ["address flush dev wifi", "address add 10.66.0.9/24 dev wifi", "neighbour replace 10.66.0.1 lladdr 02:00:00:00:00:02 dev wifi", "route replace default via 10.66.0.1", "route replace 224.0.0.0/4 dev wifi"];
    wifi(&["link set wifi up"]);
    wifi(&at_home);
    let mut c = config::load().unwrap();
    c.host = "10.9.1.2".into();
    config::save(&c).unwrap();
    s.cinema.edit(|h| {
        h.bridges.retain(|b| b.name == "Bridge A");
        h.bridges[0].host = "10.9.1.3".into();
    });
    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    let ready = || worker.shared().phase == Phase::Ready && cinema.shared().bridges[0].shared().phase == bridge::Phase::Ready;
    let net = || { let s = cinema.shared(); (s.net, s.far) };
    until("at home", 20, ready);
    wait(1.5);
    assert_eq!(net(), (Net::Home, false));

    for round in 0..2 {
        wifi(&guest);
        let left = Instant::now();
        until("the first sign", 3, || net() == (Net::Home, true));
        until("nobody waits for the old connections", 1, || worker.shared().phase == Phase::Connecting && cinema.shared().bridges[0].shared().phase == bridge::Phase::Connecting);
        until("it is certain", 6, || net() == (Net::Elsewhere, true));
        assert!(left.elapsed() > SETTLED, "not for a network that only comes up");
        // It stays like that, and the addresses stay as they were.
        wait(if round == 0 { 8.0 } else { 0.0 });
        assert_eq!(net(), (Net::Elsewhere, true));
        assert!(!ready());
        wifi(&at_home);
        let back = Instant::now();
        until("home again", 3, || net() == (Net::Home, false));
        until("everything answers again", 12, ready);
        println!("everything answers {:.1} s after coming home", back.elapsed().as_secs_f32());
    }

    // Without any network, and back.
    wifi(&["link set wifi down"]);
    until("no network", 8, || net() == (Net::Nowhere, true));
    wifi(&["link set wifi up", "route replace 224.0.0.0/4 dev wifi"]);
    until("the network is there again", 3, || net() == (Net::Home, false));
    until("everything answers", 12, ready);
    assert_eq!((config::load().unwrap().host.as_str(), config::load_home().0.bridges[0].host.as_str()), ("10.9.1.2", "10.9.1.3"));

    let before = cinema.shared().moves;
    // Two networks of the same house that know each other: the devices answer there too, so nothing is said.
    wifi(&["address flush dev wifi", "address add 10.9.2.9/24 dev wifi", "route replace 10.9.1.0/24 dev wifi", "route replace 224.0.0.0/4 dev wifi"]);
    until("another address", 3, || cinema.shared().moves == before + 1);
    until("everything answers", 12, ready);
    wait(5.0);
    assert_eq!(net(), (Net::Home, false));
}

/// The router was exchanged while the app was closed, so everybody has a new address, this device too. They are looked for at once.
#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_new_router_while_closed() {
    let s = small();
    let of = |kind: &str, last: u8, port: u16| format!("{kind}=10.9.1.{last}={port}");
    let _home = Mock::start(&s.folder, "python3", "mock_moved.py", &["--home", &of("_huesync._tcp", 2, s.ports[6]), &of("_hue._tcp", 3, s.ports[0])]);
    wifi(&["link set wifi up", "address add 10.9.1.77/24 dev wifi", "route add default via 10.9.1.2", "route replace 224.0.0.0/4 dev wifi"]);
    let mut c = config::load().unwrap();
    c.host = "10.66.0.2".into();
    config::save(&c).unwrap();
    s.cinema.edit(|h| {
        h.bridges.retain(|b| b.name == "Bridge A");
        h.bridges[0].host = "10.66.0.3".into();
    });
    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    let start = Instant::now();
    until("both are found", 24, || {
        assert_eq!(cinema.shared().net, Net::Home, "after {:?}", start.elapsed());
        worker.shared().phase == Phase::Ready && cinema.shared().bridges[0].shared().phase == bridge::Phase::Ready
    });
    println!("ready {:.1} s after the start", start.elapsed().as_secs_f32());
    assert_eq!((config::load().unwrap().host.as_str(), config::load_home().0.bridges[0].host.as_str()), ("10.9.1.2", "10.9.1.3"));
}

/// A second Wi-Fi in the house from which the box or the Bridge can be reached, but does not announce itself. The hint never comes there.
fn second_network(with_box: bool) {
    let s = small();
    s.cinema.shared().bridges.clear();
    s.cinema.edit(|h| {
        h.bridges.retain(|b| !with_box && b.name == "Bridge A");
        h.bridges.iter_mut().for_each(|b| b.host = "10.9.1.3".into());
    });
    if with_box {
        let mut c = config::load().unwrap();
        c.host = "10.9.1.2".into();
        config::save(&c).unwrap();
    } else {
        ["config.json", "config-copy.json"].iter().for_each(|n| std::fs::remove_file(config::file(n).unwrap()).unwrap());
    }
    let place = if with_box { format!("_huesync._tcp=10.9.1.2={}", s.ports[6]) } else { format!("_hue._tcp=10.9.1.3={}", s.ports[0]) };
    let _home = Mock::start(&s.folder, "python3", "mock_moved.py", &["--home", "--slow", &place]);
    let first = ["address flush dev wifi", "address add 10.9.1.77/24 dev wifi", "route replace 224.0.0.0/4 dev lo"];
    let second = ["address flush dev wifi", "address add 10.9.2.9/24 dev wifi", "route replace 10.9.1.0/24 dev wifi", "route replace 224.0.0.0/4 dev lo"];
    wifi(&["link set wifi up"]);
    wifi(&second);

    let worker = worker::start(|| ());
    let cinema = start(worker.clone(), || ());
    cinema.watch(bridge::Eyes::Lights); // it is asked every two seconds, as the box is
    let ready = || if with_box { worker.shared().phase == Phase::Ready } else { cinema.shared().bridges[0].shared().phase == bridge::Phase::Ready };
    // Gives when it was ready. For all that time and a little longer nobody says that this is another network.
    let watch = || {
        let (start, mut at) = (Instant::now(), None);
        while at.is_none_or(|at: Duration| start.elapsed() < at + Duration::from_secs(2)) {
            assert!(start.elapsed() < Duration::from_secs(12), "no answer");
            assert_eq!(cinema.shared().net, Net::Home, "after {:?}, answered after {at:?}", start.elapsed());
            if at.is_none() && ready() {
                at = Some(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        at.unwrap().as_secs_f32()
    };
    let started = watch();
    println!("ready {started:.1} s after the start");
    assert!(started < 3.5, "its first answer counts: {started}");
    // The connection from before is just in use when the network changes: the cable is cut first.
    for _ in 0..3 {
        let moves = cinema.shared().moves;
        wifi(&first);
        until("the first network", 4, || cinema.shared().moves > moves);
        until("ready there", 12, ready);
        let moves = cinema.shared().moves;
        wifi(&["address flush dev wifi"]);
        wait(2.2);
        wifi(&second);
        until("the second network", 4, || cinema.shared().moves > moves);
        let again = watch();
        println!("ready {again:.1} s after the change");
        assert!(again < 6.0, "nobody waits for the old connection: {again}");
    }
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_second_network_with_a_box() {
    second_network(true);
}

#[test]
#[ignore = "started by tools/test_cinema.sh"]
fn cinema_second_network_with_a_bridge() {
    second_network(false);
}

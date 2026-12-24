//! The devices of the cinema: which ones there are, how each kind is found and switched. A new kind of device is added here.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::androidtv::{self, Identity};
use crate::bridge::{self, wiz};
use crate::net::{Error, Lines, Service, at, descriptions, everybody, http, services};

/// What a device is for the user.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Tv,
    Amplifier,
    Player,
    SyncBox,
}

impl Role {
    /// The usual order for switching on: from the picture to the source, sync at the end.
    pub const ALL: [Role; 4] = [Role::Tv, Role::Amplifier, Role::Player, Role::SyncBox];

    pub fn symbol(self) -> &'static str {
        match self {
            Role::Tv => "tv",
            Role::Amplifier => "amplifier",
            Role::Player => "player",
            Role::SyncBox => "sync",
        }
    }

    /// Seconds to wait after a device of this kind is ready, until the user chooses something else.
    fn pause(self) -> u32 {
        match self {
            Role::Tv | Role::Amplifier => 5,
            Role::Player => 8,
            Role::SyncBox => 3,
        }
    }
}

/// How a device is spoken to.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Has its own part of the app.
    SyncBox,
    /// Google TV or Android TV of any maker.
    AndroidTv,
    Lyngdorf,
    /// Denon and Marantz.
    Denon,
    Dune,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Device {
    pub role: Role,
    pub kind: Kind,
    pub host: String,
    /// What the device calls itself.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_sha256: Option<String>,
    /// Seconds to wait after it before the next one.
    pub pause: u32,
    pub takes_part: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Off,
    On,
    /// It answers, but does not say whether it is on.
    Unclear,
}

impl From<bool> for Power {
    fn from(on: bool) -> Self {
        if on { Power::On } else { Power::Off }
    }
}

impl Device {
    pub fn new(role: Role, kind: Kind, host: &str, name: &str) -> Self {
        Self { role, kind, host: host.into(), name: name.into(), cert_sha256: None, pause: role.pause(), takes_part: true }
    }

    pub fn power(&self, own: Option<&Identity>) -> Result<Power, Error> {
        match self.kind {
            Kind::SyncBox => Ok(Power::Unclear),
            Kind::AndroidTv => Ok(androidtv::power(&self.host, own.ok_or(Error::NotPaired)?, self.cert_sha256.clone())?.into()),
            Kind::Lyngdorf => Ok(Lines::open(&at(&self.host, 84, 0))?.ask("!POWER?", |l| bracket(l, "!POWER("))?.eq("1").into()),
            Kind::Denon => {
                let mut lines = Lines::open(&at(&self.host, 23, 0))?;
                if lines.ask("PW?", |l| l.strip_prefix("PW").map(str::to_owned))? != "ON" {
                    return Ok(Power::Off);
                }
                Ok((lines.ask("ZM?", |l| l.strip_prefix("ZM").map(str::to_owned))? == "ON").into())
            }
            Kind::Dune => Ok(match dune(&self.host, "status", 3)?.as_str() {
                "standby" => Power::Off,
                "loading" | "" => Power::Unclear, // another app is in front, or it was switched off with the remote control
                _ => Power::On,
            }),
        }
    }

    /// Sends the command. Whether the device has followed is what `power` tells afterwards.
    pub fn switch(&self, own: Option<&Identity>, on: bool) -> Result<(), Error> {
        match self.kind {
            Kind::SyncBox => Ok(()),
            Kind::AndroidTv => androidtv::switch(&self.host, own.ok_or(Error::NotPaired)?, self.cert_sha256.clone(), on),
            Kind::Lyngdorf => Lines::open(&at(&self.host, 84, 0))?.send(if on { "!POWERONMAIN" } else { "!POWEROFFMAIN" }),
            Kind::Denon => {
                let mut lines = Lines::open(&at(&self.host, 23, 0))?;
                if on {
                    lines.send("PWON")?;
                    std::thread::sleep(Duration::from_millis(1100)); // the maker asks for a second
                    lines.send("ZMON")
                } else if lines.ask("Z2?", |l| l.strip_prefix("Z2").filter(|v| ["ON", "OFF"].contains(v)).map(|v| v == "ON")).unwrap_or(false) {
                    lines.send("ZMOFF") // somebody listens in the second zone
                } else {
                    lines.send("PWSTANDBY")
                }
            }
            Kind::Dune => dune(&self.host, if on { "main_screen" } else { "standby" }, 8).map(drop),
        }
    }

    /// The type is another one. The time to wait after it changes too, unless somebody has chosen it.
    pub fn becomes(&mut self, role: Role) {
        if self.pause == self.role.pause() {
            self.pause = role.pause();
        }
        self.role = role;
    }

    /// Whether this is a player that earlier versions have paired as a television, and that does not answer like one.
    pub fn is_player(&self) -> bool {
        self.kind == Kind::AndroidTv && open(&self.host, 80) && player(&self.host, 80).as_ref() == Some(&self.name)
    }

    /// The same one, spoken to as a player.
    pub fn as_player(&self) -> Self {
        let mut new = Self { kind: Kind::Dune, cert_sha256: None, ..self.clone() };
        if self.role == Role::Tv {
            new.becomes(Role::Player);
        }
        new
    }

    /// How long the device may take until it is ready.
    pub fn patience(&self, on: bool) -> Duration {
        Duration::from_secs(match (self.kind, on) {
            (_, false) => 15,
            (Kind::AndroidTv | Kind::Denon, true) => 30,
            _ => 60,
        })
    }

    /// Whether the settings of the device keep it from being switched on over the network. Only the amplifiers that can tell are asked.
    pub fn sleeps_too_deep(&self) -> bool {
        self.kind == Kind::Lyngdorf
            && Lines::open(&at(&self.host, 84, 0)).and_then(|mut l| l.ask("!STANDBYLEVEL?", |l| bracket(l, "!STANDBYLEVEL("))).is_ok_and(|level| level == "0")
    }
}

/// `1` of `!POWER(1)`.
fn bracket(line: &str, before: &str) -> Option<String> {
    Some(line.strip_prefix(before)?.strip_suffix(')')?.to_owned())
}

/// Sends a command to the player and gives its state.
fn dune(host: &str, command: &str, seconds: u64) -> Result<String, Error> {
    let answer = http(&format!("http://{}/cgi-bin/do?cmd={command}&timeout={seconds}", at(host, 80, 0)), Duration::from_secs(seconds + 2))?;
    if !answer.contains("<command_result") {
        return Err(Error::Refused("not a player".into()));
    }
    if command != "status" && parameter(&answer, "command_status") == Some("failed") {
        return Err(Error::Refused(parameter(&answer, "error_description").unwrap_or_default().into()));
    }
    Ok(parameter(&answer, "player_state").unwrap_or_default().into())
}

/// The value of `<param name="..." value="..."/>`.
fn parameter<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let tag = xml.split("<param").find(|p| p.contains(&format!("name=\"{name}\"")))?;
    tag.split_once("value=\"")?.1.split('"').next()
}

/// Something the search has found.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Device(Device),
    Bridge { about: bridge::About, host: String },
    SyncBox { host: String },
}

fn found_bridge(host: &str) -> Option<Found> {
    let about = bridge::Client::new(host, None, None).about().ok()?;
    Some(Found::Bridge { about, host: host.into() })
}

fn found_lyngdorf(host: &str) -> Option<Found> {
    let name = Lines::open(&at(host, 84, 0)).ok()?.ask("!DEVICE?", |l| bracket(l, "!DEVICE(")).ok()?;
    Some(Found::Device(Device::new(Role::Amplifier, Kind::Lyngdorf, host, name.trim_matches('"'))))
}

fn found_denon(host: &str, name: &str) -> Option<Found> {
    Lines::open(&at(host, 23, 0)).ok()?.ask("PW?", |l| l.strip_prefix("PW").map(drop)).ok()?;
    Some(Found::Device(Device::new(Role::Amplifier, Kind::Denon, host, name)))
}

fn found_dune(host: &str) -> Option<Found> {
    Some(Found::Device(Device::new(Role::Player, Kind::Dune, host, &player(host, 80)?)))
}

/// The name of the player that answers there.
fn player(host: &str, port: u16) -> Option<String> {
    let answer = http(&format!("http://{}/cgi-bin/do?cmd=status&timeout=2", at(host, port, 0)), Duration::from_secs(3)).ok()?;
    answer.contains("<command_result").then(|| parameter(&answer, "product_name").filter(|n| !n.is_empty()).unwrap_or("Dune HD").to_owned())
}

/// Some players announce themselves as a television with Android does, but only now and then answer like one. So they are asked whether they
/// are a player. One with Android TV says so at another port, and there only an app answers, which cannot switch it.
fn found_android(host: &str, name: &str) -> Found {
    let is = |port| open(host, port).then(|| player(host, port)).flatten();
    Found::Device(match (is(80), is(11080)) {
        (Some(name), _) => Device::new(Role::Player, Kind::Dune, host, &name),
        (None, Some(_)) => Device::new(Role::Player, Kind::AndroidTv, host, name),
        (None, None) => Device::new(Role::Tv, Kind::AndroidTv, host, name),
    })
}

fn open(host: &str, port: u16) -> bool {
    crate::net::connect(&at(host, port, 0), Duration::from_millis(400)).is_ok()
}

/// What announces itself at this moment, within a second; asks nobody else. What is in `listed` is only seen again, and the devices at the
/// addresses in `known` are left alone: some of them take only one connection. Also gives all that have answered.
pub fn look(listed: &[Found], known: &[String]) -> (Vec<Found>, Vec<Service>) {
    let offered = services(&["_hue._tcp", "_huesync._tcp", "_androidtvremote2._tcp", "_slactrl._tcp"], Duration::from_secs(1), crate::platform::PERMISSION, false);
    let new = offered.iter().filter(|s| !known.contains(&s.ip.to_string()));
    let found = new.filter_map(|s| listed.iter().find(|f| f.says(s)).cloned().or_else(|| announced(s))).collect();
    (tidy(found), offered)
}

fn announced(s: &Service) -> Option<Found> {
    let host = s.ip.to_string();
    match s.kind.as_str() {
        "_hue._tcp" => found_bridge(&host),
        "_huesync._tcp" => Some(Found::SyncBox { host }),
        "_androidtvremote2._tcp" => Some(found_android(&host, &s.name)),
        "_slactrl._tcp" => found_lyngdorf(&host),
        _ => None,
    }
}

/// Looks for everything the app can use in the home network, for about ten seconds. Also gives all that announce themselves, and the WiZ lamps.
pub fn search() -> (Vec<Found>, Vec<Service>, Vec<wiz::Lamp>) {
    const KINDS: [&str; 6] = ["_hue._tcp", "_huesync._tcp", "_androidtvremote2._tcp", "_slactrl._tcp", "_smb._tcp", "_afpovertcp._tcp"];
    let receivers = std::thread::spawn(|| {
        let types = ["urn:schemas-denon-com:device:ACT-Denon:1", "urn:schemas-upnp-org:device:MediaRenderer:1"];
        descriptions(&types, Duration::from_secs(4)).into_iter().filter_map(|(ip, url)| receiver(ip, &url)).collect::<Vec<_>>()
    });
    let offered = services(&KINDS, Duration::from_secs(4), crate::platform::PERMISSION, false);
    let mut found: Vec<Found> = offered.iter().filter_map(announced).collect();
    found.extend(receivers.join().unwrap_or_default());
    // Some players and amplifiers do not announce themselves, so the other addresses are asked. File servers that announce
    // themselves are left alone; others only get the question for a player on port 80 or 84.
    let known: Vec<Ipv4Addr> = offered.iter().map(|s| s.ip).collect();
    let lamps = std::thread::scope(|s| {
        let lamps = s.spawn(|| everybody(&known, |ip| wiz::found(&ip.to_string())));
        found.extend(everybody(&known, |ip| found_quiet(&ip.to_string())));
        lamps.join().unwrap_or_default()
    });
    (tidy(found), offered, lamps)
}

fn found_quiet(host: &str) -> Option<Found> {
    if open(host, 84) { found_lyngdorf(host) } else if open(host, 80) { found_dune(host) } else { None }
}

/// Denon and Marantz tell their name in the description that all UPnP devices have.
fn receiver(ip: Ipv4Addr, url: &str) -> Option<Found> {
    let text = http(url, Duration::from_secs(3)).ok()?;
    let tag = |name: &str| text.split_once(&format!("<{name}>"))?.1.split('<').next();
    let maker = tag("manufacturer")?.to_lowercase();
    (maker.contains("denon") || maker.contains("marantz")).then(|| found_denon(&ip.to_string(), tag("friendlyName").unwrap_or("Receiver")))?
}

/// What is at an address the user has typed in.
pub fn identify(host: &str) -> (Vec<Found>, Option<wiz::Lamp>) {
    let tries: [fn(&str) -> Option<Found>; 6] = [
        found_bridge,
        |h| crate::api::Client::new(h, None, None).device().is_ok_and(|d| d.device_type.starts_with("HSB")).then(|| Found::SyncBox { host: h.into() }),
        found_lyngdorf,
        |h| found_denon(h, "AV-Receiver"),
        found_dune,
        // Only an open door, so it counts least.
        |h| crate::net::connect(&at(h, 6466, 0), Duration::from_secs(2)).is_ok().then(|| found_android(h, "Google TV")),
    ];
    std::thread::scope(|s| {
        let lamp = s.spawn(|| wiz::found(host));
        let found = tries.map(|f| s.spawn(move || f(host))).into_iter().filter_map(|t| t.join().ok()?).collect();
        (found, lamp.join().ok().flatten())
    })
}

/// One entry for each device, even when it answers in several ways.
fn tidy(all: Vec<Found>) -> Vec<Found> {
    let mut out: Vec<Found> = vec![];
    for f in all {
        if !out.iter().any(|o| o.host() == f.host()) {
            out.push(f);
        }
    }
    out
}

impl Device {
    /// Whether this is what announces itself there. Somebody else may have its old address by now.
    pub fn says(&self, s: &Service) -> bool {
        let kind = match self.kind {
            Kind::AndroidTv => "_androidtvremote2._tcp",
            Kind::Lyngdorf => "_slactrl._tcp",
            Kind::SyncBox | Kind::Denon | Kind::Dune => return false,
        };
        s.kind == kind && s.ip.to_string() == self.host
    }
}

impl Found {
    fn says(&self, s: &Service) -> bool {
        match self {
            // Its name there ends with the last digits of its number: "Hue Bridge - 1A2B3C".
            Found::Bridge { about, host } => {
                s.kind == "_hue._tcp" && s.ip.to_string() == *host && about.id.get(10..).is_some_and(|end| s.name.to_uppercase().ends_with(&end.to_uppercase()))
            }
            Found::SyncBox { host } => s.kind == "_huesync._tcp" && s.ip.to_string() == *host,
            // A player stays one when a single answer is late, and what may be one is asked again.
            Found::Device(d) if d.kind == Kind::Dune => s.kind == "_androidtvremote2._tcp" && s.ip.to_string() == d.host,
            Found::Device(d) => d.role != Role::Tv && d.says(s),
        }
    }

    pub fn host(&self) -> &str {
        match self {
            Found::Device(d) => &d.host,
            Found::Bridge { host, .. } | Found::SyncBox { host } => host,
        }
    }

    /// By this it is known again: a Bridge has a number, of the others only the address is known.
    pub fn id(&self) -> &str {
        match self {
            Found::Bridge { about, .. } => &about.id,
            other => other.host(),
        }
    }

    pub fn is_tv(&self) -> bool {
        matches!(self, Found::Device(d) if d.kind == Kind::AndroidTv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read() {
        assert_eq!(bracket("!POWER(1)", "!POWER(").as_deref(), Some("1"));
        assert_eq!(bracket("!POWERZONE2(1)", "!POWER("), None);
        let xml = r#"<?xml version="1.0" ?><command_result><param name="command_status" value="ok"/><param name="player_state" value="standby"/></command_result>"#;
        assert_eq!((parameter(xml, "player_state"), parameter(xml, "state")), (Some("standby"), None));
    }

    /// A player with Android announces itself as a television does.
    #[test]
    fn a_player_is_not_taken_for_a_television() {
        let answers = |status: &'static str, body: &'static str| {
            let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let host = door.local_addr().unwrap().to_string();
            std::thread::spawn(move || {
                for mut guest in door.incoming().flatten() {
                    use std::io::{Read, Write};
                    if guest.read(&mut [0; 2048]).is_ok_and(|n| n > 0) {
                        let _ = write!(guest, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    }
                }
            });
            host
        };
        let as_player = answers("200 OK", r#"<?xml version="1.0" ?><command_result><param name="player_state" value="navigator"/><param name="product_name" value="Player 4K"/></command_result>"#);
        assert_eq!(found_android(&as_player, "Android"), Found::Device(Device::new(Role::Player, Kind::Dune, &as_player, "Player 4K")));
        for host in [answers("404 Not Found", "<html>"), answers("200 OK", "<html>the page of a television</html>"), "127.0.0.1:9".into()] {
            assert_eq!(found_android(&host, "TV"), Found::Device(Device::new(Role::Tv, Kind::AndroidTv, &host, "TV")));
            assert!(!Device::new(Role::Tv, Kind::AndroidTv, &host, "TV").is_player());
        }
        // Paired as a television by an earlier version. Its name has to be the same: somebody else may have its old address by now.
        let old = |name| Device { cert_sha256: Some("a".into()), takes_part: false, ..Device::new(Role::Tv, Kind::AndroidTv, &as_player, name) };
        assert!(old("Player 4K").is_player() && !old("TV 4K").is_player());
        assert_eq!(old("Player 4K").as_player(), Device { takes_part: false, ..Device::new(Role::Player, Kind::Dune, &as_player, "Player 4K") });
        // What somebody has chosen stays.
        assert_eq!(Device { pause: 12, ..old("Player 4K") }.as_player().pause, 12);
        assert_eq!(Device { role: Role::Amplifier, ..old("Player 4K") }.as_player().role, Role::Amplifier);
    }

    #[test]
    fn a_device_is_kept_in_the_file_as_it_is() {
        let d = Device::new(Role::Tv, Kind::AndroidTv, "10.0.0.2", "TV");
        let text = serde_json::to_string(&d).unwrap();
        assert!(text.contains(r#""role":"tv","kind":"android-tv""#), "{text}");
        assert_eq!(serde_json::from_str::<Device>(&text).unwrap(), d);
    }

    /// A look asks nobody again whom it knows, but what is at an address may be another one by now.
    #[test]
    fn who_announces_itself_is_known_again() {
        let says = |kind: &str, name: &str| Service { ip: [10, 0, 0, 7].into(), kind: kind.into(), name: name.into() };
        let bridge = Found::Bridge { about: crate::bridge::About { name: "Hall".into(), id: "001788FFFE1A2B3C".into() }, host: "10.0.0.7".into() };
        assert!(bridge.says(&says("_hue._tcp", "Hue Bridge - 1A2B3C")) && bridge.says(&says("_hue._tcp", "hue bridge - 1a2b3c")));
        assert!(!bridge.says(&says("_hue._tcp", "Hue Bridge - 1A2B3D")) && !bridge.says(&says("_androidtvremote2._tcp", "1A2B3C")));
        let tv = Found::Device(Device::new(Role::Tv, Kind::AndroidTv, "10.0.0.7", "TV"));
        assert!(!tv.says(&says("_hue._tcp", "TV")));
    }
}

//! Test aid, only in debug builds: shows the window with made-up data, without any box, and saves pictures of it.
//!
//! `CONTROL_8K_DEMO=themes=amber,rose;open;at=120,300;down;full;zoom=2;out=/tmp/x target/debug/control_8k`
//! saves /tmp/x-amber.ppm and so on: `open` with the themes open, `open=info` with the info, `at` with the pointer there, `down` with its button held, `full` maximised, `lang=en` in English,
//! `page=hue` or `page=devices` another page, `room` with the living room open, `nobox` without a Sync Box, `lost` when it has forgotten the app, `running` while the devices are being switched on, `off` when everything is off, `elsewhere` in another network and `nowhere` in none, `phone` as on a phone or tablet, `found` with a note, `first` before anything is set up, `new`, `all`, `guest` or `forgot` with something that wants to be paired, `now` while that waits for the user, `done` when it is paired, `searched` after a search, `pad` with the keys of a phone on the glass, `auto` with the theme that follows the lamps, `size=440,900` the size.

use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Vec2, ViewportCommand, pos2, vec2};

use crate::api::Status;
use crate::bridge::{self, Target, Tone};
use crate::cinema::{Need, Net, Note, Search, State, Step};
use crate::devices::{self, Found, Kind, Role};
use crate::colour;
use crate::home::{Bridge, Device, Light, Open, Page, Pages, Room, Scene, View};
use crate::look::Panel;
use crate::theme::THEMES;

const STATUS: &str = r#"{"device":{"name":"Box","deviceType":"HSB2","firmwareVersion":"3.6.0"},
  "hue":{"connectionState":"streaming","groupId":"a","groups":{"a":{"name":"TV","numLights":8}}},
  "execution":{"mode":"video","syncActive":true,"hdmiSource":"input2","brightness":130,"video":{"intensity":"moderate"}},
  "hdmi":{"input1":{"name":"PC","status":"linked"},"input2":{"name":"Player","status":"linked"},"input3":{"name":"Console","status":"unplugged"},
    "input4":{"name":"Receiver","status":"linked"},"contentSpecs":"3840 x 2160 @ 59940 - SDR"}}"#;

#[derive(Default)]
pub struct Demo {
    themes: Vec<usize>,
    pub open: Option<Panel>,
    at: Option<Pos2>,
    down: bool,
    full: bool,
    zoom: Option<f32>,
    size: Option<Vec2>,
    pub page: Page,
    running: bool,
    found: bool,
    first: bool,
    room: bool,
    pub no_box: bool,
    pub lost: bool,
    pub pad: bool,
    pub auto: bool,
    /// What wants to be paired: `new` two Bridges, `all` everything at the first start; with `now` it waits for the user.
    open_: String,
    now: bool,
    done: bool,
    searched: bool,
    off: bool,
    /// No scene was used yet.
    unused: bool,
    /// A player is paired as a television.
    mistaken: bool,
    /// A second Bridge whose lamps are in no room.
    loose: bool,
    /// No Bridge has a room.
    pub roomless: bool,
    /// There are only zones.
    zones: bool,
    /// Everything was switched off with one key.
    dark: bool,
    /// Every room is lit.
    lit: bool,
    /// There are WiZ lamps.
    wiz: bool,
    /// Somebody says what the player is.
    what: bool,
    pub net: Net,
    pub phone: bool,
    out: String,
    frame: u32,
}

fn mistaken(mut devices: Vec<Device>) -> Vec<Device> {
    let mut player = devices.remove(2);
    (player.role, player.pause) = (Role::Tv, 5);
    devices.insert(0, player);
    devices
}

impl Demo {
    pub fn from_env() -> Option<Self> {
        std::env::var("CONTROL_8K_DEMO").ok().map(|options| Self::parse(&options))
    }

    /// The size the window opens with. Wayland does not let a program change it later.
    pub fn window(&self) -> Option<Vec2> {
        Some(self.size? * self.zoom.unwrap_or(1.0))
    }

    pub fn parse(options: &str) -> Self {
        let mut demo = Self::default();
        for part in options.split(';') {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            match key {
                "themes" => demo.themes = value.split(',').filter_map(|k| THEMES.iter().position(|t| t.key == k)).collect(),
                "open" => demo.open = Some(match value { "info" => Panel::Info, "options" => Panel::Options, _ => Panel::Themes }),
                "at" => demo.at = value.split_once(',').and_then(|(x, y)| Some(pos2(x.parse().ok()?, y.parse().ok()?))),
                "down" => demo.down = true,
                "lang" => crate::text::set_language(value),
                "full" => demo.full = true,
                "size" => demo.size = value.split_once(',').and_then(|(x, y)| Some(vec2(x.parse().ok()?, y.parse().ok()?))),
                "page" => demo.page = match value { "hue" => Page::Hue, "devices" => Page::Devices, _ => Page::Sync },
                "running" => demo.running = true,
                "found" => demo.found = true,
                "first" => demo.first = true,
                "room" => demo.room = true,
                "nobox" => demo.no_box = true,
                "lost" => demo.lost = true,
                "pad" => demo.pad = true,
                "auto" => demo.auto = true,
                "new" | "all" | "forgot" | "guest" => demo.open_ = key.into(),
                "now" => demo.now = true,
                "done" => demo.done = true,
                "searched" => demo.searched = true,
                "off" => demo.off = true,
                "unused" => demo.unused = true,
                "mistaken" => demo.mistaken = true,
                "what" => demo.what = true,
                "loose" => demo.loose = true,
                "roomless" => demo.roomless = true,
                "zones" => demo.zones = true,
                "dark" => demo.dark = true,
                "lit" => demo.lit = true,
                "wiz" => demo.wiz = true,
                "elsewhere" => demo.net = Net::Elsewhere,
                "nowhere" => demo.net = Net::Nowhere,
                "phone" => demo.phone = true,
                "zoom" => demo.zoom = value.parse().ok(),
                "out" => demo.out = value.into(),
                _ => {}
            }
        }
        demo
    }

    pub fn pages(&self) -> Pages {
        Pages::at(self.page, self.room.then(|| Target::Room("Living room".into())), self.room.then(|| Target::Lamp("Floor lamp".into())), self.what.then(|| Role::Player.symbol().into()))
    }

    fn links(&self) -> Vec<Open> {
        let bridge = |id: &str, name: &str| Found::Bridge { about: bridge::About { name: name.into(), id: id.into() }, host: format!("10.0.0.{id}") };
        let of = |role, kind, name: &str| Found::Device(devices::Device::new(role, kind, name, name));
        let state = |step| if self.done { Need::Done } else if self.now { Need::Now(step) } else { Need::New };
        let mut open = vec![];
        match self.open_.as_str() {
            "forgot" => open.push(Open { lost: false, together: false, quiet: false, what: Found::SyncBox { host: "sync".into() }, state: if self.now { Need::Now(Step::Button) } else { Need::Forgot } }),
            "new" => open.extend([("c", "Wohnzimmer"), ("d", "Haus")].map(|(id, name)| Open { lost: false, together: false, quiet: false, what: bridge(id, name), state: state(Step::Button) })),
            "guest" => open.push(Open { lost: false, together: false, quiet: false, what: of(Role::Tv, Kind::AndroidTv, "TV Gast"), state: Need::New }),
            "all" => {
                open.push(Open { lost: false, together: false, quiet: false, what: Found::SyncBox { host: "10.0.0.7".into() }, state: state(Step::Button) });
                open.extend([("c", "Wohnzimmer"), ("d", "Haus")].map(|(id, name)| Open { lost: false, together: false, quiet: false, what: bridge(id, name), state: state(Step::Button) }));
                open.push(Open { lost: false, together: false, quiet: false, what: of(Role::Tv, Kind::AndroidTv, "TV 4K"), state: state(Step::Code { wrong: false }) });
                open.push(Open { lost: false, together: false, quiet: false, what: of(Role::Amplifier, Kind::Lyngdorf, "AV 8000"), state: if self.now || self.done { Need::Done } else { Need::New } });
            }
            _ => {}
        }
        for o in &mut open {
            (o.lost, o.together) = (self.open_ == "forgot", !o.waits() && o.state != Need::Done);
        }
        open
    }

    /// What is there, and what wants to be paired.
    pub fn view(&self) -> View {
        let mut view = self.rooms_and_devices();
        view.open = self.links();
        view.rooms.iter_mut().for_each(|r| r.zone |= self.zones);
        if self.open_ == "forgot" {
            view.devices.iter_mut().filter(|d| d.role == Role::SyncBox).for_each(|d| d.paired = false);
        }
        if self.searched {
            view.search = Search::Done;
        }
        if self.unused {
            view.recent.clear();
        }
        if self.open_ == "new" && !self.done {
            view.bridges.clear();
            view.rooms.clear();
            view.recent.clear();
        }
        if self.done {
            view.bridges = [("c", "Wohnzimmer"), ("d", "Haus")].map(|(id, name)| Bridge { id: id.into(), name: name.into(), answers: Some(true), forgot: false }).into();
            if self.open_ == "all" {
                view.devices = vec![Device { role: Role::SyncBox, host: "10.0.0.7".into(), model: "HSB2".into(), paired: true, state: None, pause: 3, takes_part: true }];
                for (role, name) in [(Role::Tv, "TV 4K"), (Role::Amplifier, "AV 8000")] {
                    view.devices.push(Device { role, host: name.into(), model: name.into(), paired: true, state: None, pause: 3, takes_part: true });
                }
            }
        } else if self.open_ == "all" {
            view = View { open: view.open, ..Default::default() };
            if self.now {
                view.devices = vec![Device { role: Role::Amplifier, host: "AV 8000".into(), model: "AV 8000".into(), paired: true, state: Some(State::On), pause: 5, takes_part: true }];
            }
        }
        view.net = self.net;
        if self.dark {
            view.before = Some((1_800_000_000, view.lit()));
            view.rooms.iter_mut().map(|r| &mut r.light).chain(&mut view.lamps).chain(&mut view.loose).chain(&mut view.wiz).for_each(|l| l.on = false);
            view.recent.iter_mut().chain(&mut view.scenes).for_each(|s| s.shown = false);
            view.colours.clear();
        }
        if self.lit {
            view.rooms.iter_mut().for_each(|r| r.light.on = true);
        }
        if self.net != Net::Home {
            view.bridges.iter_mut().for_each(|b| b.answers = Some(false));
        }
        if self.off {
            view.cinema_on = false;
            view.devices.iter_mut().for_each(|d| d.state = Some(State::Off));
        }
        view
    }

    /// Rooms and devices, `running` while they are being switched on.
    fn rooms_and_devices(&self) -> View {
        if self.first {
            return View { devices: vec![Device { role: Role::SyncBox, host: String::new(), model: "HSB2".into(), paired: !self.no_box, state: None, pause: 3, takes_part: true }], ..Default::default() };
        }
        let german = crate::text::language() == "de";
        let light = |target, de: &str, en: &str, symbol, on, brightness, tone| Light {
            bridge: "a".into(),
            target,
            name: if german { de } else { en }.into(),
            symbol,
            on,
            brightness,
            dims: true,
            colour: match tone { Tone::Colour(hue, full) => colour::calm(hue, full), Tone::White(m) => colour::white(m.into()) },
            tone: Some(tone),
            colours: true,
            whites: Some((153, 500)),
            led: false,
            silent: false,
        };
        let room = |de: &str, en: &str, symbol, on, brightness, tone| Room { id: en.into(), zone: false, light: light(Target::Room(en.into()), de, en, symbol, on, brightness, tone) };
        let lamp = |de: &str, en: &str, on, brightness, tone| light(Target::Lamp(en.into()), de, en, "bulb", on, brightness, tone);
        let scene = |de: &str, en: &str, room: [&str; 2], tone, shown| {
            let light = light(Target::Lamp(en.into()), de, en, "", true, 100, tone);
            Scene { bridge: "a".into(), id: en.into(), name: light.name, room: room[usize::from(!german)].into(), colour: light.colour, shown }
        };
        let (warm, soft, white) = (Tone::White(490), Tone::White(370), Tone::White(250));
        let living = ["Wohnzimmer", "Living room"];
        let pause = State::Pause(Instant::now() + Duration::from_millis(3700));
        let mut state = [State::On, pause, State::Waiting, State::Waiting].into_iter();
        let mut device = |role: Role, model: &str, paired, pause| Device {
            role,
            host: role.symbol().into(),
            model: model.into(),
            paired,
            state: if self.running { state.next() } else { Some(State::On) },
            pause,
            takes_part: true,
        };
        let devices = vec![device(Role::Tv, "TV 4K", true, 5), device(Role::Amplifier, "AV 8000", true, 5), device(Role::Player, "Player 4K", true, 8), device(Role::SyncBox, "HSB2", !self.no_box, 3)];
        let devices = if self.mistaken { mistaken(devices) } else { devices };
        let rooms = vec![
            room("Arbeitszimmer", "Office", "office", false, 60, soft),
            room("Bad", "Bathroom", "bath", false, 25, soft),
            room("Dachboden", "Attic", "attic", true, 55, Tone::Colour(0.62, 0.7)),
            room("Flur", "Hall", "hall", false, 40, soft),
            room("Küche", "Kitchen", "kitchen", true, 80, white),
            room("Schlafzimmer", "Bedroom", "bed", true, 20, soft),
            room("Wohnzimmer", "Living room", "sofa", true, 35, warm),
        ];
        let loose = [("Flur oben", "Landing", true, 60, warm), ("Galerie", "Gallery", false, 50, soft), ("Treppe", "Stairs", true, 40, white)];
        let loose: Vec<Light> = loose.into_iter().map(|(de, en, on, brightness, tone)| Light { bridge: "b".into(), ..lamp(de, en, on, brightness, tone) }).collect();
        let wiz = [("Regal", "Shelf", true, 38, Tone::Colour(0.09, 0.7)), ("Ecke", "Corner", true, 60, warm), ("Küche oben", "Kitchen above", false, 60, warm)];
        let wiz = wiz.into_iter().map(|(de, en, on, brightness, tone)| Light { bridge: "wiz".into(), target: Target::Lamp(format!("wiz {en}")), ..lamp(de, en, on, brightness, tone) });
        let mut bridges = vec![Bridge { id: "a".into(), name: living[usize::from(!german)].into(), answers: Some(true), forgot: false }];
        if self.loose {
            bridges.push(Bridge { id: "b".into(), name: "Hue Bridge Haus".into(), answers: Some(true), forgot: false });
        }
        View {
            loose: if self.loose { loose } else { vec![] },
            wiz: wiz.filter(|_| self.wiz).collect(),
            wiz_film: if self.wiz { vec!["wiz Shelf".into(), "wiz Corner".into()] } else { vec![] },
            colours: rooms.iter().filter(|r| r.light.on).map(|r| (r.light.colour, r.light.brightness as f32 / 100.0)).collect(),
            rooms: if self.roomless { vec![] } else { rooms },
            recent: if self.roomless { vec![] } else { vec![
                scene("Abendrot", "Sunset", living, Tone::Colour(0.04, 0.75), false),
                scene("Kochen", "Cooking", ["Küche", "Kitchen"], white, true),
                scene("Nachtlicht", "Nightlight", ["Schlafzimmer", "Bedroom"], warm, false),
                scene("Nordlicht", "Northern lights", ["Dachboden", "Attic"], Tone::Colour(0.45, 0.6), false),
            ] },
            scenes: vec![
                scene("Abendrot", "Sunset", living, Tone::Colour(0.04, 0.75), false),
                scene("Entspannen", "Relax", living, Tone::White(447), true),
                scene("Hell", "Bright", living, Tone::White(367), false),
                scene("Konzentrieren", "Concentrate", living, Tone::White(233), false),
                scene("Lesen", "Read", living, Tone::White(346), false),
                scene("Nachtlicht", "Nightlight", living, warm, false),
                scene("Tiefsee", "Deep sea", living, Tone::Colour(0.58, 0.8), false),
                scene("Waldrand", "Edge of the wood", living, Tone::Colour(0.3, 0.6), false),
            ],
            lamps: vec![
                lamp("Deckenlampe", "Ceiling lamp", false, 70, soft),
                lamp("Regal", "Shelf", true, 30, Tone::Colour(0.04, 0.75)),
                lamp("Stehlampe", "Floor lamp", true, 45, Tone::Colour(0.09, 0.7)),
                lamp("Tischlampe", "Table lamp", true, 30, warm),
            ],
            cinema_on: true,
            bridges,
            devices,
            running: self.running.then_some(true),
            dim: Default::default(),
            dimmed: vec!["Living room".into()],
            note: self.found.then(|| Note::Silent("AV 8000".into(), Kind::Lyngdorf)),
            ..Default::default()
        }
    }

    pub fn status() -> Status {
        let off = std::env::var("CONTROL_8K_DEMO").is_ok_and(|d| d.split(';').any(|k| k == "off"));
        serde_json::from_str(&if off { STATUS.replace("\"syncActive\":true", "\"syncActive\":false") } else { STATUS.to_owned() }).unwrap()
    }

    pub fn input(&mut self, input: &mut egui::RawInput) {
        if let Some(pos) = self.at {
            input.events.push(Event::PointerMoved(pos));
            if self.down && self.frame == 3 {
                input.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
        }
    }

    /// Once per frame. Gives the theme to show; when all of them are saved, the window closes.
    pub fn step(&mut self, ctx: &egui::Context) -> Option<usize> {
        ctx.request_repaint();
        if self.out.is_empty() {
            return None;
        }
        if let Some(zoom) = self.zoom {
            ctx.set_zoom_factor(zoom);
        }
        if self.frame == 8
            && self.full
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        self.frame += 1;
        let theme = *self.themes.first()?;
        if self.frame == 40 {
            let name = format!("{}-{}.ppm", self.out, THEMES[theme].key);
            ctx.request_screenshot(move |image| {
                let mut data = format!("P6 {} {} 255\n", image.width(), image.height()).into_bytes();
                data.extend(image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]));
                std::fs::write(name, data).unwrap();
            });
        }
        if self.frame == 44 {
            self.themes.remove(0);
            self.frame = 1;
            if self.themes.is_empty() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        Some(theme)
    }
}

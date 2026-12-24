//! The pages beside the Sync Box: the lights of the Hue Bridges, the devices of the cinema and the bar that leads to them.

use std::time::Instant;

use eframe::egui::{self, Pos2, Rect, Ui, Vec2, pos2, vec2};

use crate::bridge::{self, Target, Tone, Want, wiz};
use crate::cinema::{self, Cinema, Cmd, Need, Net, Note, Search, State, Step};
use crate::colour;
use crate::config::Dim;
use crate::devices::{Found, Kind, Role};
use crate::look::{ARROW, BODY, GAP, Look, MUTED, TEXT, WARNING};
use crate::symbol;
use crate::text::{clock, t};
use crate::theme::Rgb;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Page {
    /// The Sync Box; without one only television, amplifier and player.
    #[default]
    Sync,
    Hue,
    Devices,
}

impl Page {
    /// In the order of the bar.
    pub const ALL: [Page; 3] = [Page::Hue, Page::Sync, Page::Devices];
}

/// A lamp, or all lamps of a room together.
#[derive(Clone, Debug)]
pub struct Light {
    /// The Bridge it belongs to, and its address there.
    pub bridge: String,
    pub target: Target,
    pub name: String,
    pub symbol: &'static str,
    pub on: bool,
    /// Percent.
    pub brightness: u32,
    pub dims: bool,
    pub colour: Rgb,
    /// What it shows; `None` when the lamps of a room differ.
    pub tone: Option<Tone>,
    pub colours: bool,
    /// The white tones it knows, in mirek.
    pub whites: Option<(u32, u32)>,
    /// The Sync Box leads it, or some lamps of the room.
    pub led: bool,
    /// It does not answer.
    pub silent: bool,
}

impl Light {
    fn lamp(bridge: &str, l: &bridge::Light) -> Self {
        Self {
            bridge: bridge.into(),
            target: Target::Lamp(l.id.clone()),
            name: l.name.clone(),
            symbol: "bulb",
            on: l.on,
            brightness: l.brightness.map_or(100, |b| (b.round() as u32).clamp(1, 100)),
            dims: l.brightness.is_some() && !l.silent,
            led: l.streaming,
            silent: l.silent,
            colour: l.colour(),
            tone: l.tone(),
            colours: l.colours,
            whites: l.whites,
        }
    }
}

#[derive(Clone)]
pub struct Room {
    pub id: String,
    pub zone: bool,
    pub light: Light,
}

#[derive(Clone)]
pub struct Scene {
    pub bridge: String,
    pub id: String,
    pub name: String,
    pub room: String,
    pub colour: Rgb,
    /// The lamps show it now.
    pub shown: bool,
}

#[derive(Clone)]
pub struct Device {
    pub role: Role,
    pub host: String,
    /// What the device calls itself.
    pub model: String,
    pub paired: bool,
    pub state: Option<State>,
    /// Seconds to wait after it before the next one.
    pub pause: u32,
    pub takes_part: bool,
}

#[derive(Clone)]
pub struct Bridge {
    pub id: String,
    pub name: String,
    /// `None` while it is still being asked.
    pub answers: Option<bool>,
    /// It does not know the app any more, or it is not the same Bridge.
    pub forgot: bool,
}

impl Bridge {
    fn of(id: &str, name: String, phase: &bridge::Phase, far: bool) -> Self {
        let forgot = phase.is_forgotten(far);
        Self { id: id.into(), name, answers: (*phase != bridge::Phase::Connecting).then_some(*phase == bridge::Phase::Ready), forgot }
    }
}

/// So many rooms, lamps without a room and WiZ lamps.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Lit {
    pub rooms: usize,
    pub loose: usize,
    pub wiz: usize,
}

impl Lit {
    fn none(self) -> bool {
        self == Self::default()
    }

    /// `4 rooms, 1 light and 2 WiZ`
    fn words(self) -> String {
        let some = |n: usize, one: &str, more: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { more }));
        let all: Vec<String> = [some(self.rooms, t().room_n, t().rooms_n), some(self.loose, t().lamp_n, t().lights), some(self.wiz, "WiZ", "WiZ")].into_iter().flatten().collect();
        match all.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, others)) => format!("{} {} {last}", others.join(", "), t().and),
            None => String::new(),
        }
    }
}

/// Something that is not paired, of whatever kind.
#[derive(Clone)]
pub struct Open {
    pub what: Found,
    pub state: Need,
    /// It was paired before.
    pub lost: bool,
    /// One press on the large key pairs with it, among others.
    pub together: bool,
    /// The pages for every day shall not speak of it.
    pub quiet: bool,
}

impl Open {
    /// It is this one. There is only one Sync Box.
    fn is(&self, d: &Device) -> bool {
        if d.role == Role::SyncBox { is_box(self) } else { self.what.id() == d.host }
    }

    pub fn waits(&self) -> bool {
        matches!(self.state, Need::Now(_))
    }

    /// Symbol, kind and what it calls itself.
    fn words(&self) -> [&str; 3] {
        match &self.what {
            Found::Device(d) => [d.role.symbol(), role_name(d.role), &d.name],
            Found::Bridge { about, .. } => ["bridge", "Hue Bridge", &about.name],
            Found::SyncBox { .. } => ["sync", "Sync Box", "HSB2"],
        }
    }

    /// The strip above the bar may speak of it.
    fn told(&self) -> bool {
        !self.quiet || self.waits()
    }

    /// Without it a page stays empty, so the other pages speak of it too.
    fn matters(&self) -> bool {
        !matches!(self.what, Found::Device(_)) || self.lost
    }
}

/// Everything these pages show.
#[derive(Clone, Default)]
pub struct View {
    pub rooms: Vec<Room>,
    /// The colours of all lamps that are on, and how bright each is, from 0 to 1.
    pub colours: Vec<(Rgb, f32)>,
    /// The lamps show what a film wants, or are on their way to or from it.
    pub film: bool,
    /// Scenes and lamps of the room that is open.
    pub scenes: Vec<Scene>,
    pub lamps: Vec<Light>,
    /// The lamps that belong to no room.
    pub loose: Vec<Light>,
    pub wiz: Vec<Light>,
    /// Those of them that go off during a film.
    pub wiz_film: Vec<String>,
    /// What was lit when everything went off, and when that was (seconds since 1970).
    pub before: Option<(u64, Lit)>,
    /// The scenes used last.
    pub recent: Vec<Scene>,
    /// The cinema without a Sync Box is on.
    pub cinema_on: bool,
    pub bridges: Vec<Bridge>,
    pub devices: Vec<Device>,
    /// What wants to be paired.
    pub open: Vec<Open>,
    /// The devices are being switched on or off, one after the other.
    pub running: Option<bool>,
    pub search: Search,
    pub note: Option<Note>,
    pub dim: Dim,
    /// The rooms that are dimmed during a film.
    pub dimmed: Vec<String>,
    pub refused: bool,
    pub wiz_refused: bool,
    /// Not all lamps have been asked yet, so perhaps some are lit.
    pub asking: bool,
    /// The last search has found WiZ lamps.
    pub new_lamps: bool,
    /// Whether this device is where the paired ones are.
    pub net: Net,
}

impl View {
    /// What is lit now. Plugs do not count.
    pub fn lit(&self) -> Lit {
        let lit = |lamps: &[Light]| lamps.iter().filter(|l| l.on && l.dims).count();
        Lit { rooms: self.rooms.iter().filter(|r| !r.zone && r.light.on && r.light.dims).count(), loose: lit(&self.loose), wiz: lit(&self.wiz) }
    }

    /// The round number on the key of the devices.
    pub fn still_open(&self) -> usize {
        self.open.iter().filter(|o| o.state != Need::Done).count()
    }

    /// `open` is the room that is open.
    pub fn of(cinema: &Cinema, area: &bridge::AreaName, box_name: Option<&str>, open: Option<&Target>) -> Self {
        let s = cinema.shared();
        let together = s.together();
        // What was just paired is what somebody says it is.
        let now = |o: &cinema::Open| s.home.devices.iter().find(|d| o.state == Need::Done && d.host == o.what.id() && d.kind != Kind::SyncBox).cloned();
        let link = |o: &cinema::Open| Open {
            what: now(o).map_or_else(|| o.what.clone(), Found::Device),
            state: o.state,
            lost: o.lost,
            together: together.iter().any(|t| t.what.id() == o.what.id()),
            quiet: s.home.quiet.iter().any(|q| q == o.what.id()),
        };
        let mut view = Self {
            open: s.open.iter().map(link).collect(),
            running: s.running,
            film: s.film == Some(true) || s.running.is_some(),
            search: s.search,
            note: s.note.clone(),
            net: if s.running.is_some() { Net::Home } else { s.net }, // whatever is being switched can still be stopped
            dim: s.home.dim.clone(),
            wiz_film: s.home.wiz.iter().filter(|l| l.film).map(|l| l.id.clone()).collect(),
            before: s.kept_light().filter(|(since, _)| bridge::now().saturating_sub(*since) < bridge::DAY).map(|(since, _)| (since, Lit::default())),
            new_lamps: s.new_lamps,
            cinema_on: cinema::leader(&s.home.devices, &s.states, None).is_some_and(|d| s.states.get(&d.host) == Some(&State::On)),
            devices: s
                .home
                .devices
                .iter()
                .map(|d| Device {
                    role: d.role,
                    host: d.host.clone(),
                    model: if d.kind == Kind::SyncBox { box_name.unwrap_or_default().into() } else { d.name.clone() },
                    paired: d.kind != Kind::SyncBox || box_name.is_some(),
                    state: s.states.get(&d.host).copied(),
                    pause: d.pause,
                    takes_part: d.takes_part,
                })
                .collect(),
            ..Default::default()
        };
        for b in &s.bridges {
            let name = s.home.bridges.iter().find(|p| p.id == b.id).map(|p| p.name.clone()).unwrap_or_default();
            let b_ = b.shared();
            view.asking |= b_.phase == bridge::Phase::Connecting;
            let kept = view.before.as_mut().zip(b_.before.all.as_ref()).filter(|(all, (since, _))| all.0 == *since).map(|(all, (_, lamps))| (&mut all.1, lamps));
            if b.id == wiz::ID {
                if let Some((lit, lamps)) = kept {
                    lit.wiz = lamps.len();
                }
                view.wiz_refused = b_.refused;
                view.wiz = s.home.wiz.iter().filter_map(|l| Some(Light::lamp(&b.id, b_.lights.get(&l.id)?))).collect();
                view.colours.extend(b_.lights.values().filter(|l| l.on).map(|l| (l.colour(), l.brightness.unwrap_or(100.0).max(5.0) as f32 / 100.0)));
                continue;
            }
            if let Some((lit, lamps)) = kept {
                lit.rooms += b_.home.rooms.iter().filter(|r| !r.zone && r.has(lamps)).count();
                lit.loose += lamps.keys().filter(|id| !b_.home.rooms.iter().any(|r| !r.zone && r.lights.contains(*id))).count();
            }
            view.refused |= b_.refused;
            view.dimmed.extend(b_.home.dimmed_rooms(&area.on(&b.id), s.home.dim.rooms.as_ref()));
            view.bridges.push(Bridge::of(&b.id, name, &b_.phase, s.far));
            let lights = &b_.lights;
            view.film |= b_.restoring;
            // What only knows on and off is a plug.
            view.colours.extend(lights.values().filter(|l| l.on && !b_.gone).filter_map(|l| Some((l.colour(), l.brightness?.max(5.0) as f32 / 100.0))));
            for r in &b_.home.rooms {
                let lamps = r.lamps(lights);
                let (on, brightness, colour) = r.shows(lights, &b_.before);
                let tones: Vec<Tone> = lamps.iter().filter(|l| l.on).filter_map(|l| l.tone()).collect();
                let light = Light {
                    bridge: b.id.clone(),
                    target: Target::Room(r.group.clone()),
                    name: r.name.clone(),
                    symbol: r.symbol(),
                    on: on && !b_.gone,
                    brightness,
                    dims: r.dims(lights) && !b_.gone,
                    colour,
                    tone: tones.first().copied().filter(|first| tones.iter().all(|t| alike(*first, *t))),
                    colours: lamps.iter().any(|l| l.colours),
                    whites: lamps.iter().filter_map(|l| l.whites).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))),
                    led: r.is_led(lights) && !b_.gone,
                    silent: b_.gone,
                };
                let scene = |s: &bridge::Scene| Scene { bridge: b.id.clone(), id: s.id.clone(), name: s.name.clone(), room: r.name.clone(), colour: s.colour(), shown: s.shown(lights) };
                let scenes = b_.home.scenes.iter().filter(|s| s.room == r.id);
                view.recent.extend(scenes.clone().filter(|s_| s.home.recent.contains(&s_.id)).map(scene));
                if open == Some(&light.target) {
                    view.scenes = scenes.map(scene).collect();
                    view.lamps = lamps.iter().map(|l| Light::lamp(&b.id, l)).collect();
                }
                view.rooms.push(Room { id: r.id.clone(), zone: r.zone, light });
            }
            view.loose.extend(b_.home.without_room(lights).into_iter().map(|l| Light::lamp(&b.id, l)));
        }
        view.loose.sort_by_key(|l| l.name.to_lowercase());
        view.recent.sort_by_key(|r| s.home.recent.iter().position(|id| *id == r.id));
        view.rooms.sort_by_key(|r| (r.zone, r.light.name.to_lowercase()));
        view
    }
}

/// Whether two lamps show nearly the same.
fn alike(a: Tone, b: Tone) -> bool {
    match (a, b) {
        (Tone::White(a), Tone::White(b)) => a.abs_diff(b) < 20,
        (Tone::Colour(a, full), Tone::Colour(b, other)) => (a - b).abs().min(1.0 - (a - b).abs()) < 0.05 && (full - other).abs() < 0.15,
        _ => false,
    }
}

/// What the user wants.
#[derive(Debug, PartialEq)]
pub enum Do {
    /// Cinema on or off, with the page that belongs to it.
    Cinema(bool),
    Cancel,
    One(String),
    /// `moving` while the hand is still on the slider.
    Set { bridge: String, target: Target, want: Want, moving: bool },
    Scene { bridge: String, id: String },
    /// Somebody opens a room: what is known about it should be fresh.
    Fresh,
    AllOff,
    /// The lamps as they were before that.
    Again,
    /// This WiZ lamp, or all, goes off during a film or not.
    WizFilm(Option<String>, bool),
    RemoveWiz,
    Search(Option<String>),
    /// Everything that is open, or these. Leads to the place where that happens.
    PairAll,
    Pair(Vec<String>),
    /// To the page with the devices.
    Show,
    /// Do not speak of these any more.
    Later(Vec<String>),
    /// Everything is paired: to the first page.
    Finish,
    /// This one is not wanted: do not list it any more until the user searches.
    Hide(String),
    Add(Found),
    Code(String),
    /// With this one, or with all of them.
    StopPairing(Option<String>),
    /// These two change places.
    Swap(usize, usize),
    Pause(usize, u32),
    TakesPart(usize, bool),
    /// The device at this address is of this type.
    Is(String, Role),
    Remove(String),
    RemoveBridge(String),
    Dim(Dim),
    /// The phone shows its Wi-Fi networks.
    Wifi,
    Close,
}

/// What the pages remember between two pictures.
#[derive(Default)]
pub struct Pages {
    pub page: Page,
    /// The room that is open, and the lamp in it whose colours are shown.
    pub room: Option<Target>,
    lamp: Option<Target>,
    /// What the hand is just setting.
    held: Option<Held>,
    /// When and where a click has opened or closed a room.
    turned: Option<(f64, Pos2)>,
    /// Which card was switched last, and when.
    switched: Option<(Target, f64)>,
    /// What lies left of this belongs to the brightness of the display: a tap there switches no lamp.
    pub edge: f32,
    /// When the page has changed by itself, and where the bar begins, which works all the same.
    pub came: Option<(f64, f32)>,
    /// The scenes used last in the order in which they are shown, and when that was, counted in pictures.
    recent: (Vec<String>, u64),
    code: String,
    pub address: String,
    /// The device whose removal has to be confirmed.
    remove: Option<String>,
    /// The device of which somebody says what it is.
    kind: Option<String>,
    /// The place for the second half of a page beside the first one. `None`: below it.
    pub right: Option<Rect>,
    /// Down to where that half goes.
    pub deep: f32,
}

struct Held {
    of: Target,
    want: Want,
    /// What was sent last, and when.
    sent: Option<(f64, Want)>,
}

impl Pages {
    /// What the hand is setting there at the moment.
    fn held(&self, of: &Target) -> Want {
        self.held.as_ref().filter(|h| h.of == *of).map(|h| h.want).unwrap_or_default()
    }

    /// A slider has another value. The lamps follow while it is being moved, as fast as the Bridge likes it, and get the last value in any case.
    fn set(&mut self, ui: &Ui, light: &Light, want: Want, moving: bool, out: &mut Vec<Do>) {
        let send = |moving| Do::Set { bridge: light.bridge.clone(), target: light.target.clone(), want, moving };
        if !moving {
            self.held = None;
            return out.push(send(false));
        }
        let now = ui.input(|i| i.time);
        let pace = if matches!(light.target, Target::Room(_)) { bridge::MOVING_ROOM } else { bridge::MOVING_LAMP };
        let mut sent = self.held.take().filter(|h| h.of == light.target).and_then(|h| h.sent);
        if sent.is_none_or(|(at, last)| last != want && now - at >= pace.as_secs_f64()) {
            sent = Some((now, want));
            out.push(send(true));
        }
        self.held = Some(Held { of: light.target.clone(), want, sent });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// A click has brought something else under the hand.
    pub fn turn(&mut self, ctx: &egui::Context) {
        self.turned = ctx.input(|i| Some((i.time, i.pointer.interact_pos()?)));
    }

    /// A film that starts or ends elsewhere brings another page. A press in this moment was meant for the one before.
    pub fn come(&mut self, ctx: &egui::Context, page: Page, bar: f32) {
        self.page = page;
        self.came = Some((ctx.input(|i| i.time), bar));
    }

    /// Takes the second half of a double click away: it was meant for what lay there before.
    pub fn only_once(&self, input: &mut egui::RawInput) {
        if let Some(((_, bar), _)) = self.came.zip(input.time).filter(|((when, _), now)| now - when < 0.5) {
            input.events.retain(|e| !matches!(e, egui::Event::PointerButton { pos, pressed: true, .. } if pos.y < bar));
        }
        let Some(((_, place), _)) = self.turned.zip(input.time).filter(|((when, _), now)| now - when < 0.5) else { return };
        input.events.retain(|e| !matches!(e, egui::Event::PointerButton { pos, pressed: true, .. } if pos.distance(place) < 20.0));
    }

    /// A press on this card switches it. Not the second half of a double click, and not a finger that comes for the brightness of the display.
    fn switches(&mut self, ui: &Ui, card: &egui::Response, of: &Target) -> bool {
        if !card.clicked() || card.interact_pointer_pos().is_some_and(|at| at.x < self.edge) {
            return false;
        }
        let twice = self.has_just_switched(ui, of);
        self.switched = Some((of.clone(), ui.input(|i| i.time)));
        !twice
    }

    fn has_just_switched(&self, ui: &Ui, of: &Target) -> bool {
        self.switched.as_ref().is_some_and(|(last, when)| last == of && ui.input(|i| i.time) - when < 0.5)
    }

    /// The second half of a double click: the hand presses once more where it has just opened or closed a room. Something else lies there now.
    fn again(&self, ui: &Ui) -> bool {
        ui.input(|i| {
            let hand = i.pointer.interact_pos().filter(|_| i.pointer.primary_down() || i.pointer.primary_released());
            self.turned.zip(hand).is_some_and(|((when, place), at)| i.time - when < 0.5 && at.distance(place) < 20.0)
        })
    }

    /// No television shows a code any more, so what was typed of it is of no use.
    pub fn forget_code(&mut self) {
        self.code.clear();
    }

    /// No question stays open on the page with the devices.
    pub fn ask_nothing(&mut self) {
        (self.remove, self.kind) = (None, None);
    }

    /// Asks what this device is, or asks no more. The question that was open goes, and with it other things may come under the hand.
    fn asks_kind(&mut self, ctx: &egui::Context, host: &str) {
        self.kind = if self.kind.as_deref() == Some(host) { None } else { Some(host.to_owned()) };
        self.remove = None;
        self.turn(ctx);
    }

    /// To this page as it is after the start. What was typed stays.
    pub fn home(&mut self, page: Page) {
        (self.page, self.room, self.lamp) = (page, None, None);
        self.ask_nothing();
    }

    /// The address as it was typed so far.
    #[cfg(test)]
    pub fn typed(&self) -> &str {
        &self.address
    }

    #[cfg(test)]
    pub fn code(&mut self) -> &mut String {
        &mut self.code
    }

    pub fn new(page: Page) -> Self {
        Self { page, ..Default::default() }
    }

    #[cfg(debug_assertions)]
    pub fn at(page: Page, room: Option<Target>, lamp: Option<Target>, kind: Option<String>) -> Self {
        Self { page, room, lamp, kind, ..Default::default() }
    }
}

const TILE: f32 = 66.0;

/// So far a hand has to go sideways on the slider of a dark lamp until it lights it.
const SIDEWAYS: f32 = 8.0;
/// Height of the bar at the bottom.
pub const BAR: f32 = 76.0;

/// The second half of a double click: it would undo what the first one has begun.
fn second(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary))
}

/// The words on this large key have changed under the hand a moment ago, perhaps because of another remote control: the press was meant for
/// what stood there before.
fn changed(ui: &Ui, key: &'static str, title: &str) -> bool {
    let (id, now, picture) = (egui::Id::unique(key), ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    let known: Option<(String, f64, u64)> = ui.data(|d| d.get_temp(id));
    let since = match known {
        Some((words, since, _)) if words == title => since,
        // Whoever has just come to this page reads it first.
        Some((_, _, last)) if picture - last <= 1 => now,
        _ => f64::NEG_INFINITY,
    };
    ui.data_mut(|d| d.insert_temp(id, (title.to_owned(), since, picture)));
    now - since < 1.0
}

/// The place of the large key as long as the Sync Box does not answer, so that nothing moves when it does. It switches nothing.
pub fn main_place(look: &Look, ui: &mut Ui, state: &str) {
    changed(ui, "film", state);
    look.big(ui, "sync", "Sync Box", state, false);
}

/// The button that switches between cinema and light, on both pages at the same place.
pub fn main_button(look: &Look, ui: &mut Ui, on: bool, running: Option<bool>, with_box: bool, out: &mut Vec<Do>) {
    let (title, below, lit) = match (running, on) {
        (Some(true), _) => (t().starting, t().starting_below, true),
        (Some(false), _) => (t().ending, t().starting_below, false),
        (None, true) if !with_box => (t().cinema_running, t().to_hue, true),
        (None, false) if !with_box => (t().cinema_off, t().cinema_off_below, false),
        (None, true) => (t().sync_running, t().to_hue, true),
        (None, false) => (t().sync_off, t().to_sync, false),
    };
    let changed = changed(ui, "film", title);
    if look.big(ui, if with_box { "sync" } else { "tv" }, title, below, lit) && !second(ui) && !changed {
        out.push(if running.is_some() { Do::Cancel } else { Do::Cinema(!on) });
    }
}

/// Television, amplifier and player with their state; a click switches only this one.
pub fn cinema(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    let shown: Vec<&Device> = view.devices.iter().filter(|d| if d.role == Role::SyncBox { view.running.is_some() } else { d.takes_part || view.running.is_none() }).collect();
    if view.devices.iter().all(|d| d.role == Role::SyncBox) {
        return;
    }
    ui.add_space(6.0);
    look.label(ui, t().cinema, 13.0, MUTED);
    let across = shown.len().clamp(1, 4);
    let width = (ui.available_width() - GAP * (across as f32 - 1.0)) / across as f32;
    for row in shown.chunks(across) {
        ui.horizontal(|ui| {
            for d in row {
                let (state, lit) = match d.state {
                    Some(State::On) => (t().on.to_owned(), 1.0),
                    Some(State::Off) => (t().idle.to_owned(), 0.0),
                    Some(State::Unclear) => (t().unclear.to_owned(), 0.0),
                    Some(State::Silent) => (t().silent.to_owned(), 0.0),
                    Some(State::Forgot) => (t().repair.to_lowercase(), 0.0),
                    Some(State::Waiting) => (t().waiting.to_owned(), 0.0),
                    Some(State::Switching) => (t().switching.to_owned(), 0.45),
                    Some(State::Pause(until)) => {
                        let left = until.saturating_duration_since(Instant::now()).as_secs_f32().ceil();
                        (format!("{} {left} s", t().still), if view.running == Some(true) { 0.75 } else { 0.25 })
                    }
                    None => ("…".to_owned(), 0.0),
                };
                if look.device(ui, d.role.symbol(), role_name(d.role), &state, lit, vec2(width, 78.0)) && view.running.is_none() {
                    out.push(Do::One(d.host.clone()));
                }
            }
        });
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Tv => t().tv,
        Role::Amplifier => t().amplifier,
        Role::Player => t().player,
        Role::SyncBox => "Sync Box",
    }
}

/// What went wrong, until the user closes it.
pub fn note(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    let Some(note) = &view.note else { return };
    let text = match note {
        Note::Silent(name, kind) => {
            let hint = match kind {
                Kind::Lyngdorf => t().hint_lyngdorf,
                Kind::Denon => t().hint_denon,
                Kind::Dune => t().hint_dune,
                Kind::AndroidTv => t().hint_tv,
                Kind::SyncBox => "",
            };
            format!("{name}: {} {hint}", t().no_answer).trim_end().to_owned()
        }
        Note::Slow(name) => format!("{name}: {}", t().too_slow),
        Note::NotPaired(name) => format!("{name}: {}", t().pair_again),
        Note::TooDeep(name) => format!("{name}: {}", t().hint_lyngdorf),
        Note::NoSync => t().no_sync.to_owned(),
        Note::CannotSave => t().cannot_save.to_owned(),
        Note::Damaged => t().damaged.to_owned(),
    };
    look.sheet(ui, |ui| {
        ui.horizontal_top(|ui| {
            let width = ui.available_width() - 40.0;
            ui.vertical(|ui| {
                ui.set_width(width);
                look.label(ui, text, 14.0, WARNING);
            });
            if look.sign(ui, "×", t().close, false, 28.0) {
                out.push(Do::Close);
            }
        });
    });
}

/// The key for pairing, at the place where the other pages have theirs.
pub fn pair_key(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    let waits = view.open.iter().any(Open::waits);
    let done = view.open.iter().any(|o| o.state == Need::Done);
    // Of several televisions somebody has to choose one, so the key leaves them out.
    let open: Vec<&Open> = view.open.iter().filter(|o| o.together).collect();
    let (title, below, lit, what) = match &open[..] {
        [] if done && !waits => (t().done.to_owned(), if view.open.iter().all(|o| o.state == Need::Done) { t().done_below } else { t().done_but_tvs }, true, Do::Finish),
        _ if waits => (t().pairing_waits.to_owned(), t().starting_below, true, Do::StopPairing(None)),
        [] if view.search == Search::Running => (t().looking.to_owned(), t().looking_below, false, Do::Show),
        [] => (t().look_for.to_owned(), t().look_for_below, false, Do::Search(None)),
        [one] => (t().pair_one.replace("{}", one.words()[1]), if one.lost { t().forgot } else { t().new_found }, true, Do::PairAll),
        _ => (t().pair_all.to_owned(), t().pair_these, true, Do::PairAll),
    };
    let changed = changed(ui, "pair", &title);
    if look.big(ui, "devices", &title, below, lit) && !second(ui) && !changed {
        out.push(what);
    }
}

/// Something that wants to be paired: what it is, how it stands, one key, and while it waits what to do now.
fn open_line(look: &Look, ui: &mut Ui, o: &Open, pages: &mut Pages, out: &mut Vec<Do>) {
    let [symbol, name, model] = o.words();
    // A Sync Box that was paired cannot be taken out, only paired again.
    let has_cross = !o.waits() && o.state != Need::Done && !(o.lost && symbol == "sync");
    let paired = if let (Found::Device(d), Need::Done) = (&o.what, o.state) { (d.role != Role::SyncBox).then_some(d) } else { None };
    let asks = paired.is_some_and(|d| pages.kind.as_ref() == Some(&d.host));
    let name = if asks { t().what_is_it } else { name };
    look.sheet(ui, |ui| {
        let mut card = ui.max_rect().expand(14.0);
        card.min.y += 5.0; // the name stands lower here
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (at, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
            symbol::draw(ui.painter(), symbol, at.shrink(3.0), TEXT);
            if o.state == Need::Now(Step::Button) {
                look.pulse(ui, symbol, at.shrink(3.0));
            }
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_width(ui.available_width() - if has_cross { 154.0 } else { 118.0 });
                look.label(ui, name, 16.0, TEXT);
                let state = match o.state {
                    Need::New | Need::Now(_) | Need::Done => "",
                    Need::Forgot => t().forgot,
                    Need::Missed => t().missed,
                };
                if state.is_empty() { look.label(ui, model, 13.0, MUTED) } else { look.label(ui, state, 13.0, WARNING) };
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if o.state == Need::Done {
                    look.label(ui, t().paired, 15.0, TEXT);
                    ui.add_space(8.0);
                    let (at, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
                    symbol::draw(ui.painter(), "check", at, look.shine());
                } else {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let asks = pages.remove.as_deref() == Some(o.what.id());
                    if has_cross && look.sign(ui, "×", if o.lost { t().remove } else { t().not_wanted }, asks, 26.0) {
                        if o.lost {
                            pages.remove = if asks { None } else { Some(o.what.id().to_owned()) };
                        } else {
                            out.push(Do::Hide(o.what.id().to_owned()));
                        }
                    }
                    if look.button(ui, if o.waits() { t().cancel } else { t().pair }, false, 110.0, 34.0) && !second(ui) {
                        out.push(if o.waits() { Do::StopPairing(Some(o.what.id().to_owned())) } else { Do::Add(o.what.clone()) });
                    }
                }
            });
        });
        if o.lost && has_cross && pages.remove.as_deref() == Some(o.what.id()) {
            // With it go its order and its pause, so it is asked.
            let yes = egui::Frame::NONE.inner_margin(egui::Margin { left: 52, right: 0, top: 2, bottom: 2 }).show(ui, |ui| removal(look, ui, pages)).inner;
            if yes {
                out.push(if symbol == "bridge" { Do::RemoveBridge(o.what.id().to_owned()) } else { Do::Remove(o.what.id().to_owned()) });
            }
        }
        if let Some(d) = paired {
            if title(look, ui, card, &d.host, name, asks) && !second(ui) {
                pages.asks_kind(ui.ctx(), &d.host);
            }
            if asks && let Some(role) = kinds(look, ui, d.role) {
                pages.kind = None;
                pages.turn(ui.ctx());
                out.push(Do::Is(d.host.clone(), role));
            }
        }
        let Need::Now(step) = o.state else { return };
        egui::Frame::NONE.inner_margin(egui::Margin { left: 52, right: 0, top: 2, bottom: 2 }).show(ui, |ui| match step {
            Step::Preparing => look.wait(ui, t().one_moment),
            Step::Button => {
                look.label(ui, if symbol == "sync" { t().press } else { t().press_bridge }, 16.0, TEXT);
            }
            Step::Code { wrong } => {
                let label = look.label(ui, if wrong { t().wrong_code } else { t().tv_code }, 16.0, if wrong { WARNING } else { TEXT });
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 90.0 - 24.0 - ui.spacing().item_spacing.x).min(150.0);
                    let field = field(look, ui, o.what.id(), &mut pages.code, "1A2B3C", width).labelled_by(label.id);
                    let ok = pages.code.trim().len() == 6;
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled_ui(ok, |ui| look.button(ui, "OK", true, 90.0, 36.0)).inner || enter) && ok {
                        out.push(Do::Code(pages.code.trim().to_owned()));
                    }
                });
            }
        });
    });
}

/// What is open among the things without which a page stays empty.
fn core(view: &View, only: impl Fn(&Open) -> bool) -> Vec<&Open> {
    view.open.iter().filter(|o| (o.matters() || o.waits()) && o.state != Need::Done && only(o)).collect()
}

fn ids(open: Vec<&Open>) -> Vec<String> {
    open.iter().map(|o| o.what.id().to_owned()).collect()
}

/// It in a few words: symbol, what it is, and what is wrong.
fn speak(view: &View, only: impl Fn(&Open) -> bool) -> Option<(&str, String, &'static str)> {
    let core = core(view, only);
    let first = core.first()?.words();
    let same = core.iter().all(|o| o.words()[1] == first[1]);
    Some(match (core.iter().find(|o| o.lost), core.len()) {
        _ if core.iter().any(|o| o.waits()) => (first[0], t().pairing_waits.to_owned(), t().at_devices),
        (Some(f), _) => (f.words()[0], f.words()[1].to_owned(), t().forgot),
        (_, 1) => (first[0], format!("{} {}", first[1], t().was_found), ""),
        (_, n) if same => (first[0], format!("{n} {} {}", if first[0] == "sync" { t().boxes } else { "Hue Bridges" }, t().was_found), ""),
        (_, n) => ("devices", format!("{n} {} {}", t().devices, t().was_found), ""),
    })
}

/// The width that the symbol and the keys of the line above the bar take from its words. Only what was found can be sent away.
fn strip_keys(below: &str) -> f32 {
    34.0 + 12.0 + if below.is_empty() { 160.0 } else { 122.0 }
}

/// Height of the line above the bar. On a narrow phone its words need more than one row.
pub fn strip_height(ui: &Ui, view: &View, width: f32) -> f32 {
    let Some((_, title, below)) = speak(view, Open::told) else { return 0.0 };
    let high = |text: String, size: f32| ui.painter().layout(text, egui::FontId::proportional(size), TEXT, width - 28.0 - strip_keys(below)).size().y;
    let words = if below.is_empty() { high(title, 16.0) } else { high(title, 16.0) + high(below.to_owned(), 13.0) };
    (words + 28.0).max(66.0)
}

/// What the pages for every day say about pairing: only that there is something, with the way there. Above the bar, where it moves nothing.
pub fn strip(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    let Some((symbol, title, below)) = speak(view, Open::told) else { return };
    let waits = view.open.iter().any(Open::waits);
    let width = ui.available_width() - 28.0 - strip_keys(below);
    look.sheet(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (at, _) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
            symbol::draw(ui.painter(), symbol, at, look.shine());
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(width);
                if below.is_empty() && ui.painter().layout_no_wrap(title.clone(), egui::FontId::proportional(16.0), TEXT).size().x <= width {
                    ui.add_space(6.0);
                }
                look.label(ui, title, 16.0, TEXT);
                if !below.is_empty() {
                    look.label(ui, below, 13.0, MUTED);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !waits && below.is_empty() {
                    if look.sign(ui, "×", t().later, false, 28.0) {
                        out.push(Do::Later(ids(core(view, Open::told))));
                    }
                    ui.add_space(10.0);
                }
                if look.button(ui, if waits { t().show } else { t().pair }, true, 110.0, 36.0) && !second(ui) {
                    out.push(if waits { Do::Show } else { Do::Pair(ids(core(view, Open::told))) });
                }
            });
        });
    });
}

/// Whether there is something to say above the bar, that the page itself does not say.
pub fn has_strip(view: &View, page: Page, empty: bool) -> bool {
    let said = match page {
        Page::Sync => empty && speak(view, is_box).is_some(),
        Page::Hue => empty && speak(view, is_bridge).is_some(),
        Page::Devices => true,
    };
    !said && speak(view, Open::told).is_some()
}

pub fn is_box(o: &Open) -> bool {
    matches!(o.what, Found::SyncBox { .. })
}

pub fn is_bridge(o: &Open) -> bool {
    matches!(o.what, Found::Bridge { .. })
}

/// There is no Bridge whose lamps could be shown.
pub fn no_lights(view: &View) -> bool {
    nothing(view) && view.bridges.iter().all(|b| b.forgot)
}

/// There is no room and no lamp.
fn nothing(view: &View) -> bool {
    view.rooms.is_empty() && view.loose.is_empty() && view.wiz.is_empty()
}

/// A page has nothing to show, because its device is not paired: what there is instead, and one key. `texts`: never paired, forgotten.
pub fn nothing_yet(look: &Look, ui: &mut Ui, view: &View, symbol: &str, texts: [&str; 2], only: fn(&Open) -> bool, out: &mut Vec<Do>) {
    let forgot = view.open.iter().any(|o| only(o) && o.lost);
    let waits = view.open.iter().any(|o| only(o) && o.waits());
    let found = speak(view, only);
    look.sheet(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            let (at, _) = ui.allocate_exact_size(vec2(72.0, 72.0), egui::Sense::hover());
            symbol::draw(ui.painter(), symbol, at, MUTED);
            ui.add_space(4.0);
            look.label(ui, texts[usize::from(forgot)], 17.0, TEXT);
            look.label(ui, if forgot && !waits { t().once_more } else { found.as_ref().map_or(t().none_there, |f| &f.1) }, 14.0, MUTED);
            ui.add_space(6.0);
            let (key, what) = if waits { (t().show, Do::Show) } else if found.is_some() { (t().pair, Do::Pair(ids(core(view, |o| only(o) || o.told())))) } else { (t().to_devices, Do::Show) };
            if look.button(ui, key, true, 210.0, 44.0) && !second(ui) {
                out.push(what);
            }
            ui.add_space(6.0);
        });
    });
}

/// The second half of a page, below the first one or beside it. Gives down to where it goes.
pub fn beside(ui: &mut Ui, right: Option<Rect>, add: impl FnOnce(&mut Ui)) -> f32 {
    let Some(place) = right else {
        add(ui);
        return ui.min_rect().bottom();
    };
    let mut half = ui.new_child(egui::UiBuilder::new().max_rect(place).scope_id(egui::Id::unique("the right half")));
    add(&mut half);
    half.min_rect().bottom()
}

/// Whether this page has two halves at the moment. `empty`: its device is not paired.
pub fn has_halves(view: &View, pages: &Pages, empty: bool, ready: bool) -> bool {
    match pages.page {
        Page::Sync => ready,
        Page::Hue => !empty && !nothing(view),
        Page::Devices => !settled(view).0.is_empty() || !settled(view).1.is_empty() || !view.wiz.is_empty(),
    }
}

/// Instead of the devices, or above them: this phone or computer is in another network, or in none. `phone`: with the key that leads to its Wi-Fi.
pub fn away(look: &Look, ui: &mut Ui, view: &View, phone: bool, out: &mut Vec<Do>) {
    let (symbol, title) = if view.net == Net::Nowhere { ("no_wifi", t().nowhere) } else { ("wifi", t().elsewhere) };
    look.sheet(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            let (at, _) = ui.allocate_exact_size(vec2(72.0, 72.0), egui::Sense::hover());
            symbol::draw(ui.painter(), symbol, at, look.shine());
            ui.add_space(4.0);
            look.label(ui, title, 19.0, TEXT);
            look.label(ui, t().only_at_home, 15.0, TEXT);
            ui.add_space(6.0);
            if phone {
                if look.button(ui, t().choose_wifi, true, 210.0, 44.0) && !second(ui) {
                    out.push(Do::Wifi);
                }
                ui.add_space(6.0);
            }
        });
    });
}

/// The hand on the slider of a lamp.
#[derive(Clone, Copy)]
struct Hand {
    from: Pos2,
    /// It wants to change the brightness. `None`: that is not to be seen yet.
    strokes: Option<bool>,
    /// The lamp has been switched just before: this is the second half of a double tap.
    second: bool,
}

/// What the key at the right end of a card leads to.
struct More<'a> {
    name: &'a str,
    open: bool,
    /// There is something behind it at the moment.
    works: bool,
}

/// A room or a lamp: a press switches it, on as it was before. In it lie its brightness and the key for more. Gives whether that was pressed.
fn tile(look: &Look, ui: &mut Ui, light: &Light, more: Option<More>, pages: &mut Pages, out: &mut Vec<Do>) -> bool {
    let tinted = look.tinted(light.colour);
    let held = pages.held(&light.target);
    let on = held.on.unwrap_or(light.on);
    let ink = if on { TEXT } else { MUTED };
    let mut value = held.brightness.unwrap_or(light.brightness);
    let lit = if on { 0.22 + 0.38 * value as f32 / 100.0 } else { 0.0 };
    let percent = |value: u32| format!("{value}{}", t().percent);
    let states = match on {
        _ if light.silent => [t().silent.to_owned(), t().silent.to_owned()],
        _ if light.led => [t().sync_running.to_owned(), "Sync".to_owned()],
        true if light.dims => [percent(value), percent(value)],
        true => [t().on.to_owned(), t().on.to_owned()],
        false if light.dims => [format!("{} · {}", t().idle, percent(value)), t().idle.to_owned()],
        false => [t().idle.to_owned(), t().idle.to_owned()],
    };
    let size = vec2(ui.available_width(), TILE);
    let (rect, card) = tinted.card(ui, &format!("{}: {}", light.name, states[0]), on, lit, size);
    // What the Sync Box leads would not obey.
    if pages.switches(ui, &card, &light.target) && !light.led {
        pages.set(ui, light, Want::on(!on), false, out);
    }
    if card.gained_focus() {
        card.scroll_to_me(None); // whoever goes through the cards with the keys wants to see them
    }
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let id = |what| (format!("{:?}", light.target), what);
    symbol::draw(ui.painter(), light.symbol, Rect::from_center_size(pos2(rect.left() + 34.0, rect.center().y), vec2(32.0, 32.0)), ink);
    let way = if more.is_some() { ARROW } else { 0.0 };
    let part = |x: f32, y: f32, right: f32, height: f32| Rect::from_min_max(rect.min + vec2(x, y), pos2(rect.right() - way - right, rect.top() + y + height));
    let mut words = child(ui, part(66.0, 7.0, 66.0, 26.0), id("place"), "words");
    words.horizontal(|ui| {
        let room = ui.available_width() - ui.spacing().item_spacing.x;
        let wide = |text: &str, size: f32| ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), TEXT).size().x;
        let [long, brief] = &states;
        let state = if wide(&light.name, 16.0) + wide(long, 13.0) <= room { long } else { brief };
        look.label(ui, short(ui, &light.name, 16.0, room - wide(state, 13.0)), 16.0, TEXT);
        look.label(ui, state, 13.0, MUTED);
    });
    tinted.shown_switch(ui, pos2(rect.right() - way - 37.0, rect.top() + 20.0), card.id.with("switch"), on);
    let mut below = child(ui, part(66.0, 34.0, 14.0, 28.0), id("place"), "slider");
    if !light.dims {
        tinted.groove(&below);
    } else {
        let slider = if on { tinted.slider(&mut below, &mut value, 100, 1.0) } else { tinted.dark_slider(&mut below, &mut value, light.brightness) };
        let at = slider.interact_pointer_pos().unwrap_or_default();
        if slider.drag_started() {
            let second = pages.has_just_switched(ui, &light.target);
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
            ui.data_mut(|d| d.insert_temp(slider.id, Hand { from, strokes: (on && !second).then_some(true), second }));
        }
        // On a dark lamp a tap is not meant for the place it has met, but for the lamp, and up or down is not meant for it at all.
        let hand: Option<Hand> = ui.data_mut(|d| {
            let hand = d.get_temp_mut_or_insert_with(slider.id, || Hand { from: at, strokes: None, second: false });
            let way = at - hand.from;
            if hand.strokes.is_none() && slider.dragged() && way.length() >= SIDEWAYS {
                hand.strokes = Some(way.x.abs() >= way.y.abs());
            }
            Some(*hand)
        }).filter(|_| slider.dragged() || slider.drag_stopped());
        if hand.map_or(slider.changed(), |h| h.strokes == Some(true)) {
            // It is lit once. After that a room can be spoken to as a whole again.
            let lights = if on { held.on.filter(|_| !light.on) } else { Some(true) };
            pages.set(ui, light, Want { on: lights, ..Want::brightness(value.max(1)) }, slider.dragged(), out);
        } else if !on && !light.led && slider.drag_stopped() && hand.is_some_and(|h| !h.second) && ui.input(|i| i.pointer.primary_clicked()) {
            pages.set(ui, light, Want::on(true), false, out);
            pages.switched = Some((light.target.clone(), ui.input(|i| i.time)));
        }
    }
    more.is_some_and(|m| tinted.arrow(ui, rect, card.id.with("more"), &format!("{}: {}", light.name, m.name), m.open, m.works))
}

/// The name, cut off where it would run into what stands beside it.
fn short(ui: &Ui, name: &str, size: f32, width: f32) -> String {
    let wide = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), egui::FontId::proportional(size), TEXT).size().x;
    if wide(name) <= width {
        return name.to_owned();
    }
    let mut kept: Vec<char> = name.chars().collect();
    loop {
        kept.pop();
        let cut = format!("{}…", kept.iter().collect::<String>().trim_end());
        if kept.is_empty() || wide(&cut) <= width {
            return cut;
        }
    }
}

/// The colours and white tones a room or a lamp can show.
fn tones(look: &Look, ui: &mut Ui, light: &Light, pages: &mut Pages, out: &mut Vec<Do>) {
    if !light.on {
        return;
    }
    let tone = pages.held(&light.target).tone.or(light.tone);
    let place = |what: &'static str| egui::UiBuilder::new().scope_id(egui::Id::unique((format!("{:?}", light.target), what)));
    if light.colours {
        look.label(ui, t().colour, 13.0, MUTED);
        let knob = if let Some(Tone::Colour(hue, full)) = tone { Some(vec2(hue, 1.0 - full)) } else { None };
        let name = format!("{}: {}", light.name, t().colour);
        let new = ui.scope_builder(place("colour"), |ui| look.field_of_colours(ui, &name, 92.0, |x, y| colour::calm(x, 1.0 - y), knob)).inner;
        if let Some((Vec2 { x, y }, moving)) = new {
            pages.set(ui, light, Want::tone(Tone::Colour(x, 1.0 - y)), moving, out);
        }
    }
    if let Some((cold, warm)) = light.whites.filter(|w| w.1 > w.0) {
        look.label(ui, t().white, 13.0, MUTED);
        let range = (warm - cold) as f32;
        let mirek = |x: f32| warm as f32 - x * range;
        let knob = if let Some(Tone::White(m)) = tone { Some(vec2(((warm as f32 - m as f32) / range).clamp(0.0, 1.0), 0.5)) } else { None };
        let name = format!("{}: {}", light.name, t().white);
        let new = ui.scope_builder(place("white"), |ui| look.field_of_colours(ui, &name, 34.0, |x, _| colour::white(mirek(x).into()), knob)).inner;
        if let Some((at, moving)) = new {
            pages.set(ui, light, Want::tone(Tone::White(mirek(at.x).round() as u32)), moving, out);
        }
    }
}

fn scenes(look: &Look, ui: &mut Ui, scenes: &[Scene], across: usize, with_room: bool, out: &mut Vec<Do>) {
    let width = (ui.available_width() - GAP * (across as f32 - 1.0)) / across as f32;
    for row in scenes.chunks(across) {
        ui.horizontal(|ui| {
            for s in row {
                if look.tinted(s.colour).scene(ui, &s.name, if with_room { &s.room } else { "" }, s.shown, vec2(width, 48.0)) && !second(ui) {
                    out.push(Do::Scene { bridge: s.bridge.clone(), id: s.id.clone() });
                }
            }
        });
    }
}

/// The lights: all rooms, or the one that is open.
pub fn lights(look: &Look, ui: &mut Ui, view: &View, pages: &mut Pages, out: &mut Vec<Do>) {
    // One that has forgotten the app is spoken of above the bar.
    for b in view.bridges.iter().filter(|b| b.answers == Some(false) && !b.forgot) {
        look.label(ui, format!("{}: {}", b.name, t().no_answer), BODY, WARNING);
    }
    let (asked, was, lamp) = (out.len(), pages.room.clone(), pages.lamp.clone());
    match view.rooms.iter().find(|r| Some(&r.light.target) == pages.room.as_ref()) {
        Some(room) => open_room(look, ui, view, room, pages, out),
        None => rooms(look, ui, view, pages, out),
    }
    if pages.again(ui) {
        out.truncate(asked);
        pages.held = None;
        (pages.room, pages.lamp) = (was.clone(), lamp);
    }
    if pages.room != was {
        pages.turn(ui.ctx());
    }
    if !ui.input(|i| i.pointer.any_down()) {
        pages.held = None; // the slider has gone away under the hand
    }
    if view.refused {
        look.label(ui, t().bridge_refused, BODY, WARNING);
    }
    if view.wiz_refused {
        look.label(ui, t().wiz_refused, BODY, WARNING);
    }
}

/// One key for all lamps: off, and afterwards on again as they were.
fn all_lamps(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    let lit = view.lit();
    let led = view.rooms.iter().map(|r| &r.light).chain(&view.loose).any(|l| l.led);
    // As long as something may be lit it says off.
    let before = view.before.filter(|_| lit.none() && !led && !view.asking);
    let words = match before {
        Some((since, before)) => format!("{} · {} {}", before.words(), t().as_at, clock(since)),
        _ if lit.none() && led => t().only_sync.to_owned(),
        _ if lit.none() && view.asking => t().connecting.to_owned(),
        _ if lit.none() => t().none_lit.to_owned(),
        _ if led => format!("{} {} · {}", lit.words(), t().rooms_on, t().ends_sync),
        _ if view.wiz.is_empty() => format!("{} {}", lit.words(), t().rooms_on),
        _ => format!("{} · {} {}", t().both_makes, lit.words(), t().rooms_on),
    };
    let (symbol, title, what) = if before.is_some() { ("bulb", t().again, Do::Again) } else { ("moon", t().all_off, Do::AllOff) };
    let changed = changed(ui, "all lamps", title);
    if look.big(ui, symbol, title, &words, false) && !second(ui) && !changed {
        out.push(what);
    }
}

fn rooms(look: &Look, ui: &mut Ui, view: &View, pages: &mut Pages, out: &mut Vec<Do>) {
    if nothing(view) {
        if view.bridges.iter().any(|b| b.answers.is_none()) {
            look.wait(ui, t().connecting);
        }
        return;
    }
    all_lamps(look, ui, view, out);
    if !view.recent.is_empty() {
        look.label(ui, t().recent, 13.0, MUTED);
        // The one that is pressed comes first only when the page is opened again: nothing changes places under the finger.
        let picture = ui.ctx().cumulative_pass_nr();
        let (places, last) = &pages.recent;
        let mut recent = view.recent.clone();
        if picture - last <= 1 && recent.iter().all(|s| places.contains(&s.id)) {
            recent.sort_by_key(|s| places.iter().position(|id| *id == s.id));
        }
        pages.recent = (recent.iter().map(|s| s.id.clone()).collect(), picture);
        scenes(look, ui, &recent, 2, true, out);
        ui.add_space(4.0);
    }
    pages.deep = beside(ui, pages.right, |ui| {
        let mut first = true;
        let mut heading = |ui: &mut Ui, title: &str, lights: &mut dyn Iterator<Item = &Light>| {
            if !std::mem::take(&mut first) {
                ui.add_space(4.0);
            }
            look.label(ui, format!("{title} · {} {}", lights.filter(|l| l.on).count(), t().rooms_on), 13.0, MUTED);
        };
        for (zone, title) in [(false, t().rooms), (true, t().zones)] {
            let rooms: Vec<&Room> = view.rooms.iter().filter(|r| r.zone == zone).collect();
            if !rooms.is_empty() {
                heading(ui, title, &mut rooms.iter().map(|r| &r.light));
            }
            for room in rooms {
                if tile(look, ui, &room.light, Some(More { name: t().more, open: false, works: true }), pages, out) {
                    (pages.room, pages.lamp) = (Some(room.light.target.clone()), None);
                    out.push(Do::Fresh);
                }
            }
        }
        for (of, title) in [(&view.loose, t().no_room), (&view.wiz, "WiZ")] {
            if !of.is_empty() {
                heading(ui, title, &mut of.iter());
                lamps(look, ui, of, pages, out);
            }
        }
    });
}

/// Single lamps, each with its colours when the key for that is pressed.
fn lamps(look: &Look, ui: &mut Ui, lamps: &[Light], pages: &mut Pages, out: &mut Vec<Do>) {
    for lamp in lamps {
        let open = pages.lamp.as_ref() == Some(&lamp.target);
        // A colour would light it, so there is nothing to choose in the dark.
        let more = (lamp.colours || lamp.whites.is_some()).then_some(More { name: t().more_colour, open: open && lamp.on, works: lamp.on });
        if tile(look, ui, lamp, more, pages, out) && !second(ui) {
            pages.lamp = (!open).then(|| lamp.target.clone());
        }
        if pages.lamp.as_ref() == Some(&lamp.target) {
            egui::Frame::NONE.inner_margin(egui::Margin { left: 20, right: 0, top: 0, bottom: 6 }).show(ui, |ui| tones(look, ui, lamp, pages, out));
        }
    }
}

fn open_room(look: &Look, ui: &mut Ui, view: &View, room: &Room, pages: &mut Pages, out: &mut Vec<Do>) {
    let leave = ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.button_clicked(egui::PointerButton::Extra1));
    ui.horizontal(|ui| {
        if look.small(ui, "back", t().back, false, 36.0) || leave {
            pages.room = None;
        }
        look.label(ui, t().rooms, 16.0, TEXT);
    });
    tile(look, ui, &room.light, None, pages, out);
    if !view.scenes.is_empty() {
        look.label(ui, t().scenes, 13.0, MUTED);
        scenes(look, ui, &view.scenes, 3, false, out);
    }
    tones(look, ui, &room.light, pages, out);
    let lit = view.lamps.iter().filter(|l| l.on).count();
    ui.add_space(4.0);
    pages.deep = beside(ui, pages.right, |ui| {
        look.label(ui, format!("{} · {lit} {}", t().lamps, t().rooms_on), 13.0, MUTED);
        lamps(look, ui, &view.lamps, pages, out);
    });
}

/// A field for typing. With its own number it stays open when something appears above it.
fn field(look: &Look, ui: &mut Ui, of: &str, text: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.scope_builder(egui::UiBuilder::new().scope_id(egui::Id::unique((of, "field"))), |ui| look.field(ui, text, hint, width)).inner
}

/// A place of its own inside a tile; what lies in it does not move anything else.
fn child(ui: &mut Ui, place: Rect, of: impl std::hash::Hash + std::fmt::Debug, what: &str) -> Ui {
    // Its own number, so that a slider stays in the hand when a line appears above it.
    ui.new_child(egui::UiBuilder::new().max_rect(place).scope_id(egui::Id::unique((of, what))))
}

/// What the symbol, `gekoppelt` and the cross take of a tile; the rest is for the words.
const BESIDE: f32 = 202.0;

/// A tile with symbol, name and model; gives the place for more and the tile itself.
fn card(look: &Look, ui: &mut Ui, id: &str, [symbol, name, model]: [&str; 3], bright: bool, height: f32) -> (Ui, Rect) {
    let rect = look.plate(ui, height, 0.0);
    symbol::draw(ui.painter(), symbol, Rect::from_center_size(pos2(rect.left() + 34.0, rect.top() + 29.0), vec2(34.0, 34.0)), if bright { TEXT } else { MUTED });
    let mut inner = child(ui, Rect::from_min_max(rect.min + vec2(66.0, 8.0), rect.max - vec2(12.0, 6.0)), id, "inner");
    inner.spacing_mut().item_spacing.y = 2.0;
    let width = rect.width() - BESIDE;
    let mut words = child(&mut inner, Rect::from_min_size(rect.min + vec2(66.0, 8.0), vec2(width, 42.0)), id, "words");
    words.spacing_mut().item_spacing.y = 2.0;
    for (text, size, ink) in [(name, 16.0, TEXT), (model, 13.0, MUTED)] {
        let text = short(&words, text, size, width);
        look.label(&mut words, text, size, ink);
    }
    (inner, rect)
}

fn right(ui: &mut Ui, rect: Rect, id: &str, add: impl FnOnce(&mut Ui)) {
    let place = Rect::from_min_max(pos2(rect.right() - 160.0, rect.top() + 8.0), pos2(rect.right() - 12.0, rect.top() + 50.0));
    child(ui, place, id, "right").with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
}

/// `Paired`, and the way to take the device out again.
fn paired(look: &Look, ui: &mut Ui, rect: Rect, id: &str, removable: bool, pages: &mut Pages) {
    right(ui, rect, id, |ui| {
        if removable && look.sign(ui, "×", t().remove, pages.remove.as_deref() == Some(id), 26.0) {
            pages.remove = if pages.remove.as_deref() == Some(id) { None } else { Some(id.to_owned()) };
            pages.kind = None;
        }
        look.label(ui, t().paired, 13.0, TEXT);
        let (at, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
        symbol::draw(ui.painter(), "check", at, look.shine());
    });
}

/// The symbol and the name are a key: it opens the choice of what the device is. Gives whether it was pressed.
fn title(look: &Look, ui: &mut Ui, card: Rect, id: &str, name: &str, open: bool) -> bool {
    let wide = ui.painter().layout_no_wrap(name.to_owned(), egui::FontId::proportional(16.0), TEXT).size().x;
    let place = Rect::from_min_max(card.min + vec2(6.0, 4.0), pos2((card.left() + 66.0 + wide + 28.0).min(card.right() - 136.0), card.top() + 51.0));
    let response = ui.interact(place, egui::Id::unique((id, "title")), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), open, t().change_kind));
    look.focus(ui, &response, place, 10.0);
    let ink = if response.hovered() || open { TEXT } else { MUTED };
    symbol::draw(ui.painter(), "more", Rect::from_center_size(pos2(place.right() - 14.0, card.top() + 18.0), vec2(14.0, 14.0)), ink);
    response.clicked()
}

/// What a device can be. Gives what was chosen.
fn kinds(look: &Look, ui: &mut Ui, now: Role) -> Option<Role> {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let width = ((ui.available_width() - 2.0 * GAP) / 3.0).min(118.0);
        [Role::Tv, Role::Amplifier, Role::Player].into_iter().filter(|&role| look.button(ui, role_name(role), role == now, width, 32.0)).last()
    })
    .inner
}

fn removal(look: &Look, ui: &mut Ui, pages: &mut Pages) -> bool {
    let mut yes = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        yes = look.button(ui, t().remove, true, 118.0, 32.0);
        if yes || look.button(ui, t().cancel, false, 118.0, 32.0) {
            pages.remove = None;
            pages.turn(ui.ctx());
        }
    });
    yes
}

/// Everything that is paired. Somebody without a Sync Box needs no line for it; the search finds a new one.
fn all_paired(view: &View) -> (Vec<(usize, &Device)>, Vec<&Bridge>) {
    let devices = view.devices.iter().enumerate().filter(|(_, d)| d.paired && !view.open.iter().any(|o| o.is(d) && o.state != Need::Done));
    (devices.collect(), view.bridges.iter().filter(|b| !b.forgot).collect())
}

/// The same without what was just paired: that stays above until the page is left.
fn settled(view: &View) -> (Vec<(usize, &Device)>, Vec<&Bridge>) {
    let (mut devices, mut bridges) = all_paired(view);
    devices.retain(|(_, d)| !view.open.iter().any(|o| o.is(d)));
    bridges.retain(|b| !view.open.iter().any(|o| o.what.id() == b.id));
    (devices, bridges)
}

pub fn devices(look: &Look, ui: &mut Ui, view: &View, pages: &mut Pages, out: &mut Vec<Do>) {
    let count = { let (devices, bridges) = all_paired(view); devices.len() + bridges.len() };
    look.label(ui, if count == 0 { t().none_yet.to_owned() } else { format!("{count} {}", if count == 1 { t().one_paired } else { t().count_paired }) }, BODY, MUTED);
    pair_key(look, ui, view, out);
    if !view.open.is_empty() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            look.label(ui, t().new_found, 13.0, MUTED);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if view.search == Search::Running {
                    look.label(ui, t().looks, 13.0, MUTED);
                } else if (view.open.iter().any(|o| o.together) || view.still_open() > 0 && view.still_open() < view.open.len()) && !view.open.iter().any(Open::waits) && look.button(ui, t().look_on, false, 124.0, 28.0) {
                    out.push(Do::Search(None));
                }
            });
        });
        for o in &view.open {
            open_line(look, ui, o, pages, out);
        }
    }
    if view.search == Search::Done {
        look.sheet(ui, |ui| {
            let label = look.label(ui, if !view.open.is_empty() { t().not_there } else if view.new_lamps { t().wiz_new } else { t().nothing_new }, 15.0, TEXT);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 110.0 - 24.0 - ui.spacing().item_spacing.x).min(170.0);
                field(look, ui, "address", &mut pages.address, "192.168.…", width).labelled_by(label.id);
                let ok = pages.address.trim().parse::<std::net::Ipv4Addr>().is_ok();
                if ui.add_enabled_ui(ok, |ui| look.button(ui, t().search, false, 110.0, 36.0)).inner {
                    out.push(Do::Search(Some(pages.address.trim().to_owned())));
                }
            });
        });
    }
    pages.deep = beside(ui, pages.right, |ui| paired_ones(look, ui, view, pages, out));
}

/// What is paired, in the order in which it is switched on, and what happens to the other lamps.
fn paired_ones(look: &Look, ui: &mut Ui, view: &View, pages: &mut Pages, out: &mut Vec<Do>) {
    let (shown, bridges) = settled(view);
    let away = view.net != Net::Home;
    let long = |text: String, size: f32| ui.painter().layout_no_wrap(text, egui::FontId::proportional(size), TEXT).size().x;
    // On a narrow phone the pause and the switch have room beside each other only without this word, and then no line has it.
    let widest = shown.iter().filter(|(_, d)| d.role != Role::SyncBox).map(|(_, d)| long(format!("{} {} s", t().then, d.pause), 14.0)).fold(0.0, f32::max);
    let then = widest + long(t().takes_part.into(), BODY) < ui.available_width() - 218.0;
    if shown.len() + bridges.len() > 0 {
        ui.add_space(4.0);
        look.label(ui, if shown.len() > 1 { t().paired_order } else { t().all_paired }, 13.0, MUTED);
    }
    for (n, &(i, d)) in shown.iter().enumerate() {
        let asks = pages.kind.as_deref() == Some(&d.host);
        let name = if asks { t().what_is_it.to_owned() } else { format!("{}. {}", n + 1, role_name(d.role)) };
        let model = if away && !asks { t().not_reached } else { &d.model };
        let (mut inner, rect) = card(look, ui, &d.host, [d.role.symbol(), &name, model], !away, 92.0);
        paired(look, &mut inner, rect, &d.host, d.role != Role::SyncBox, pages);
        // Not every device says truly what it is.
        if d.role != Role::SyncBox && title(look, ui, rect, &d.host, &name, asks) && !second(ui) {
            pages.asks_kind(ui.ctx(), &d.host);
        }
        if asks {
            if let Some(role) = kinds(look, &mut child(&mut inner, Rect::from_min_max(rect.min + vec2(12.0, 52.0), rect.max - vec2(12.0, 6.0)), &d.host, "kinds"), d.role) {
                pages.kind = None;
                pages.turn(ui.ctx());
                out.push(Do::Is(d.host.clone(), role));
            }
            continue;
        }
        if n > 0 && look.small(&mut child(ui, Rect::from_min_size(rect.min + vec2(20.0, 54.0), vec2(28.0, 28.0)), &d.host, "earlier"), "up", t().earlier, false, 28.0) && !second(ui) {
            out.push(Do::Swap(i, shown[n - 1].0));
        }
        let mut below = child(&mut inner, Rect::from_min_max(rect.min + vec2(66.0, 52.0), rect.max - vec2(12.0, 6.0)), &d.host, "below");
        if d.role != Role::SyncBox && pages.remove.as_deref() == Some(&d.host) {
            if removal(look, &mut below, pages) {
                out.push(Do::Remove(d.host.clone()));
            }
            continue;
        }
        below.horizontal(|ui| {
            let mut takes_part = d.takes_part;
            // The button switches between cinema and light by means of the Sync Box, so that one always takes part.
            if d.role != Role::SyncBox && look.switch(ui, &mut takes_part, t().takes_part) {
                out.push(Do::TakesPart(i, takes_part));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if look.sign(ui, "+", t().longer, false, 28.0) {
                    out.push(Do::Pause(i, (d.pause + 1).min(120)));
                }
                look.label(ui, if then { format!("{} {} s", t().then, d.pause) } else { format!("{} s", d.pause) }, 14.0, TEXT);
                if look.sign(ui, "−", t().shorter, false, 28.0) {
                    out.push(Do::Pause(i, d.pause.saturating_sub(1)));
                }
            });
        });
    }
    for b in bridges {
        let asks = pages.remove.as_deref() == Some(&b.id);
        let rooms = view.rooms.iter().filter(|r| r.light.bridge == b.id && !r.zone).count();
        let model = match b.answers {
            _ if away => t().not_reached.to_owned(),
            None => t().connecting.to_owned(),
            Some(false) if b.forgot => String::new(),
            Some(false) => t().not_reached.to_owned(),
            Some(true) => {
                let has = match (rooms, view.loose.iter().filter(|l| l.bridge == b.id).count()) {
                    (0, 0) => t().no_lamps.to_owned(),
                    (0, 1) => format!("1 {}", t().one_lamp),
                    (0, n) => format!("{n} {}", t().lamps),
                    (1, _) => format!("1 {}", t().one_room),
                    (n, _) => format!("{n} {}", t().rooms),
                };
                // On a narrow phone the name alone reads better than a cut number. What the line above says already can go before that.
                let brief = b.name.strip_prefix("Hue Bridge").map(|n| n.trim_start_matches([' ', '-', '–'])).filter(|n| !n.is_empty()).unwrap_or(&b.name);
                let fits = |line: &String| short(ui, line, 13.0, ui.available_width() - BESIDE) == *line;
                [format!("{} · {has}", b.name), format!("{brief} · {has}")].into_iter().find(fits).unwrap_or(b.name.clone())
            }
        };
        let (mut inner, rect) = card(look, ui, &b.id, ["bridge", "Hue Bridge", &model], b.answers == Some(true) && !away, if asks { 92.0 } else { 58.0 });
        paired(look, &mut inner, rect, &b.id, true, pages);
        if asks && removal(look, &mut child(&mut inner, Rect::from_min_max(rect.min + vec2(66.0, 52.0), rect.max - vec2(12.0, 6.0)), &b.id, "below"), pages) {
            out.push(Do::RemoveBridge(b.id.clone()));
        }
    }
    if !view.wiz.is_empty() {
        wiz_lamps(look, ui, view, pages, out);
    }
    if view.bridges.is_empty() || shown.is_empty() {
        return;
    }
    dimming(look, ui, view, out);
}

/// The WiZ lamps: how many there are, and which of them go off during a film.
fn wiz_lamps(look: &Look, ui: &mut Ui, view: &View, pages: &mut Pages, out: &mut Vec<Do>) {
    let asks = pages.remove.as_deref() == Some(wiz::ID);
    look.sheet(ui, |ui| {
        ui.horizontal(|ui| {
            let (at, _) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
            symbol::draw(ui.painter(), "bulb", at, TEXT);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                look.label(ui, t().wiz_lamps, 16.0, TEXT);
                look.label(ui, format!("{} {}", view.wiz.len(), t().wiz_found), 13.0, MUTED);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if look.sign(ui, "×", t().remove, asks, 26.0) {
                    pages.remove = (!asks).then(|| wiz::ID.to_owned());
                    pages.kind = None;
                }
            });
        });
        if asks {
            if removal(look, ui, pages) {
                out.push(Do::RemoveWiz);
            }
            return;
        }
        let mut on = !view.wiz_film.is_empty();
        if look.switch(ui, &mut on, t().wiz_film) {
            out.push(Do::WizFilm(None, on));
        }
        if view.wiz.len() < 2 || view.wiz_film.is_empty() {
            return;
        }
        look.label(ui, t().wiz_which, 13.0, MUTED);
        ui.horizontal_wrapped(|ui| {
            for l in &view.wiz {
                let Target::Lamp(id) = &l.target else { continue };
                let chosen = view.wiz_film.contains(id);
                if choice(look, ui, &l.name, chosen) {
                    out.push(Do::WizFilm(Some(id.clone()), !chosen));
                }
            }
        });
    });
}

/// One of several that can be chosen, as wide as its name.
fn choice(look: &Look, ui: &mut Ui, name: &str, chosen: bool) -> bool {
    let width = 26.0 + ui.painter().layout_no_wrap(name.to_owned(), egui::FontId::proportional(BODY), TEXT).size().x;
    look.button(ui, name, chosen, width, 32.0)
}

/// What happens to the other lamps during a film.
fn dimming(look: &Look, ui: &mut Ui, view: &View, out: &mut Vec<Do>) {
    look.sheet(ui, |ui| {
        ui.horizontal(|ui| {
            let (at, _) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
            symbol::draw(ui.painter(), "bulb", at, if view.dim.on { TEXT } else { MUTED });
            ui.add_space(6.0);
            let mut on = view.dim.on;
            if look.switch(ui, &mut on, t().dim_others) {
                out.push(Do::Dim(Dim { on, ..view.dim.clone() }));
            }
        });
        if !view.dim.on {
            return;
        }
        ui.horizontal(|ui| {
            look.label(ui, t().dim_to, 14.0, TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let set = |level| Do::Dim(Dim { level, ..view.dim.clone() });
                if look.sign(ui, "+", t().brighter, false, 28.0) {
                    out.push(set((view.dim.level + 5).min(80)));
                }
                look.label(ui, if view.dim.level == 0 { t().idle.to_owned() } else { format!("{}{}", view.dim.level, t().percent) }, 14.0, TEXT);
                if look.sign(ui, "−", t().darker, false, 28.0) {
                    out.push(set(view.dim.level.saturating_sub(5)));
                }
            });
        });
        look.label(ui, t().dim_rooms, 13.0, MUTED);
        ui.horizontal_wrapped(|ui| {
            for r in view.rooms.iter().filter(|r| !r.zone) {
                let chosen = view.dimmed.contains(&r.id);
                if choice(look, ui, &r.light.name, chosen) {
                    // Also rooms of a Bridge that does not answer just now stay chosen.
                    let mut rooms = view.dim.rooms.clone().unwrap_or_else(|| view.dimmed.clone());
                    if chosen { rooms.retain(|id| *id != r.id) } else { rooms.push(r.id.clone()) }
                    out.push(Do::Dim(Dim { rooms: Some(rooms), ..view.dim.clone() }));
                }
            }
        });
    });
}

/// The way to the pages, for looking there without switching anything. `with_box`: the first page is about a Sync Box, and not only about
/// television, amplifier and player. `open`: so many devices are not paired.
pub fn bar(look: &Look, ui: &mut Ui, page: Page, with_box: bool, open: usize) -> Option<Page> {
    let width = (ui.available_width() - 2.0 * GAP) / 3.0;
    ui.horizontal(|ui| {
        Page::ALL.iter().fold(None, |hit, to| {
            let (symbol, name) = match to {
                Page::Sync if with_box => ("sync", "Sync Box"),
                Page::Sync => ("tv", t().cinema),
                Page::Hue => ("bulb", t().light),
                Page::Devices => ("devices", t().devices),
            };
            if look.tab(ui, symbol, name, *to == page, vec2(width, 56.0), if *to == Page::Devices { open } else { 0 }) { Some(*to) } else { hit }
        })
    })
    .inner
}

/// Carries out what the user wants. Gives the page to go to.
pub fn carry_out(what: Do, cinema: &Cinema) -> Option<Page> {
    match what {
        Do::Cinema(on) => {
            cinema.send(Cmd::All(on));
            return Some(if on { Page::Sync } else { Page::Hue });
        }
        Do::Cancel => cinema.send(Cmd::Cancel),
        Do::One(host) => cinema.send(Cmd::One(host)),
        Do::Set { bridge, target, want, moving } => {
            cinema.shared().bridges.iter().filter(|b| b.id == bridge).for_each(|b| b.send(bridge::Cmd::Set { target: target.clone(), want, moving }));
        }
        Do::Scene { bridge, id } => {
            cinema.shared().bridges.iter().filter(|b| b.id == bridge).for_each(|b| b.send(bridge::Cmd::Scene(id.clone())));
            if cinema.shared().home.recent.first() != Some(&id) {
                cinema.edit(|h| {
                    h.recent.retain(|r| *r != id);
                    h.recent.insert(0, id);
                    h.recent.truncate(4);
                });
            }
        }
        Do::Fresh => cinema.fresh(),
        Do::AllOff => cinema.all_off(),
        Do::Again => cinema.again(),
        Do::WizFilm(id, off) => cinema.wiz_in_films(id.as_deref(), off),
        Do::RemoveWiz => cinema.remove_wiz(),
        Do::Search(host) => cinema.search(host),
        Do::PairAll => {
            cinema.add_all(None);
            return Some(Page::Devices);
        }
        Do::Pair(ids) => {
            cinema.add_all(Some(&ids));
            return Some(Page::Devices);
        }
        Do::Show => return Some(Page::Devices),
        Do::Later(ids) => cinema.be_quiet(ids),
        Do::Finish => {} // the window knows which page is the first one
        Do::Hide(id) => cinema.hide(&id),
        Do::Add(found) => cinema.add(found),
        Do::Code(code) => cinema.code(code),
        Do::StopPairing(id) => cinema.stop_pairing(id.as_deref()),
        Do::Swap(a, b) => cinema.edit(|h| if a.max(b) < h.devices.len() { h.devices.swap(a, b) }),
        Do::Pause(i, seconds) => cinema.edit(|h| h.devices.iter_mut().skip(i).take(1).for_each(|d| d.pause = seconds)),
        Do::TakesPart(i, on) => cinema.edit(|h| h.devices.iter_mut().skip(i).take(1).for_each(|d| d.takes_part = on)),
        Do::Is(host, role) => cinema.is_a(&host, role),
        Do::Remove(host) => cinema.remove(&host),
        Do::RemoveBridge(id) => cinema.remove_bridge(&id),
        Do::Dim(dim) => cinema.edit(|h| h.dim = dim),
        Do::Wifi => crate::platform::wifi(),
        Do::Close => cinema.close_note(),
    }
    None
}

#[cfg(test)]
#[path = "home_test.rs"]
mod tests;

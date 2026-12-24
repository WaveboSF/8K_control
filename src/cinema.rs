//! The cinema: switches the devices one after the other, and lets Sync Box and lamps play together.

use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::androidtv::{self, Identity};
use crate::api::{self, Status};
use crate::bridge::{self, AreaName, Around, wiz};
use crate::config;
use crate::devices::{self, Device, Found, Kind, Power, Role};
use crate::net::{self, Error, Service};
use crate::rest;
use crate::worker;

pub enum Cmd {
    /// Everything on (sync at the end) or off (sync first).
    All(bool),
    /// Only the device at this address, to the other state.
    One(String),
    Cancel,
    /// The Sync Box has lost its Bridge: do something about it now.
    Relink,
}

/// What is known about a device at the moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Off,
    On,
    /// It answers, but does not say whether it is on.
    Unclear,
    /// No answer.
    Silent,
    /// It does not know the app any more, or another device has its address.
    Forgot,
    /// Its turn comes later.
    Waiting,
    /// The command is sent, the device is not ready yet.
    Switching,
    /// It is ready; the next one follows at this time.
    Pause(Instant),
}

impl From<Power> for State {
    fn from(p: Power) -> Self {
        match p {
            Power::Off => State::Off,
            Power::On => State::On,
            Power::Unclear => State::Unclear,
        }
    }
}

impl From<Error> for State {
    fn from(e: Error) -> Self {
        if matches!(e, Error::NotPaired | Error::WrongCertificate) { State::Forgot } else { State::Silent }
    }
}

/// Where this device is, compared with everything that is paired.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Net {
    #[default]
    Home,
    /// In another network than all of them, and none of them has answered there.
    Elsewhere,
    /// In no network.
    Nowhere,
}

/// Something the user should know, with the name of the device.
#[derive(Clone, PartialEq, Debug)]
pub enum Note {
    /// It does not answer, so it cannot be switched on. The kind tells which setting may be the reason.
    Silent(String, Kind),
    /// It took the command and did not follow in time.
    Slow(String),
    NotPaired(String),
    /// Its settings keep it from being switched on over the network.
    TooDeep(String),
    /// Sync did not start.
    NoSync,
    CannotSave,
    /// What was kept cannot be read any more.
    Damaged,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Search {
    #[default]
    Never,
    Running,
    Done,
}

/// Something in the home network that is not paired, or was just paired.
pub struct Open {
    pub what: Found,
    pub state: Need,
    /// It was paired before.
    pub lost: bool,
    /// Somebody has typed its address: it is one more, also when it calls itself like another one.
    typed: bool,
    /// It has answered while the app looked around by itself, and how many looks it has missed since.
    announced: bool,
    missed: u32,
    /// When it was seen last, by the clock on the wall: a phone may have slept since.
    seen: SystemTime,
    /// While it is being paired.
    pairing: Option<Pairing>,
}

/// What has to be done about it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Need {
    /// Found in the home network, never paired.
    New,
    /// It was paired and does not know the app any more.
    Forgot,
    /// Pairing has not worked.
    Missed,
    /// It is being paired.
    Now(Step),
    /// Just paired. It stays in its place until the page is left, so that nothing moves away under the eyes.
    Done,
}

/// A pairing under way.
#[derive(Clone)]
struct Pairing {
    code: Sender<String>,
    stop: Arc<AtomicBool>,
}

impl Open {
    fn new(what: Found, lost: bool) -> Self {
        Self { what, state: if lost { Need::Forgot } else { Need::New }, lost, typed: false, announced: false, missed: 0, seen: SystemTime::now(), pairing: None }
    }

    /// Ends its pairing, if there is one, and is open as before.
    fn stop(&mut self) {
        if let Some(p) = self.pairing.take() {
            p.stop.store(true, Ordering::Relaxed);
        }
        if self.state != Need::Done {
            self.state = if self.lost { Need::Forgot } else { Need::New };
        }
    }

    fn waits(&self) -> bool {
        matches!(self.state, Need::Now(_))
    }

    /// It has gone, for example because the phone is in another home now.
    fn is_gone(&self) -> bool {
        let silent = self.seen.elapsed().unwrap_or(STALE);
        let gone = if self.announced { self.missed >= ROUNDS && silent > MISSING } else { silent >= STALE };
        matches!(self.state, Need::New | Need::Missed) && !self.lost && gone
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Preparing,
    /// The television shows a code.
    Code { wrong: bool },
    /// The button on the box or the Bridge has to be pressed.
    Button,
}

#[derive(Default)]
pub struct Shared {
    pub home: config::Home,
    /// The file with it as this window knows it. `None` in a window with made-up data.
    kept: Option<Vec<u8>>,
    pub bridges: Vec<bridge::Handle>,
    /// What somebody looks at, also for Bridges that come later.
    eyes: bridge::Eyes,
    /// By the address of the device; the Sync Box has none.
    pub states: BTreeMap<String, State>,
    /// The devices are being switched on or off, one after the other.
    pub running: Option<bool>,
    /// The film is over, and the lamps come back in a moment.
    pub ending: bool,
    /// Whether the lamps are as they should be during a film, also while its end is not certain yet. `None` until the first answer.
    pub film: Option<bool>,
    /// A film runs without the Sync Box, as long as the television is on.
    pub alone: bool,
    /// When the devices were last asked, by the clock on the wall.
    pub asked: Option<SystemTime>,
    pub search: Search,
    /// The last search has found WiZ lamps that were not known.
    pub new_lamps: bool,
    /// What is there and not paired.
    pub open: Vec<Open>,
    /// Who has announced itself when the app looked last.
    there: Vec<Service>,
    /// Bridges that are not wanted, as they were found: nobody asks them again at every look.
    unwanted: Vec<Found>,
    pub note: Option<Note>,
    pub net: Net,
    /// The first sign of that, before it is certain. Until a paired device answers, whoever answers at its address is perhaps a stranger.
    pub far: bool,
    /// How often this device has got another address. What was asked before that counts no more.
    moves: u32,
}

/// The device that tells whether the cinema is on when there is no Sync Box: the television, or whatever else is on.
/// `before` told it until now, so it is also the one to end the film.
pub fn leader<'a>(devices: &'a [Device], states: &BTreeMap<String, State>, before: Option<&str>) -> Option<&'a Device> {
    let mut order: Vec<&Device> = devices.iter().filter(|d| d.takes_part && d.role != Role::SyncBox).collect();
    order.sort_by_key(|d| [Role::Tv, Role::Amplifier, Role::Player].iter().position(|r| *r == d.role));
    let tells = |d: &&&Device| states.get(&d.host) == Some(&State::On) || before == Some(d.host.as_str());
    order.iter().find(tells).or(order.first()).copied()
}

impl Shared {
    /// When everything went off, and how many lamps were lit then.
    pub fn kept_light(&self) -> Option<(u64, usize)> {
        let all: Vec<(u64, usize)> = self.bridges.iter().filter_map(|b| b.shared().before.all.as_ref().map(|(since, lamps)| (*since, lamps.len()))).collect();
        let newest = all.iter().map(|a| a.0).max()?;
        Some((newest, all.iter().filter(|a| a.0 == newest).map(|a| a.1).sum()))
    }

    /// What one press pairs with. A code appears only on a television that can be meant: the first one, or the only thing there is.
    pub fn together(&self) -> Vec<&Open> {
        let open: Vec<&Open> = self.open.iter().filter(|o| !o.waits() && o.state != Need::Done).collect();
        let tv = open.len() == 1 || open.iter().filter(|o| o.what.is_tv()).count() == 1 && !self.home.devices.iter().any(|d| d.kind == Kind::AndroidTv);
        open.into_iter().filter(|o| o.lost || tv || !o.what.is_tv()).collect()
    }
}

type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Cinema {
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    repaint: Repaint,
    /// Asks for the states now instead of at the next turn.
    poke: Sender<()>,
    /// Looks around now.
    look: Sender<()>,
    /// Somebody can see the window.
    front: Arc<AtomicBool>,
    /// Somebody looks at the page with the devices.
    page: Arc<AtomicBool>,
    sync_box: worker::Handle,
}

pub fn start(sync_box: worker::Handle, repaint: impl Fn() + Send + Sync + 'static) -> Cinema {
    let (tx, rx) = channel();
    let (poke, poked) = channel();
    let (look, asked) = channel();
    let repaint: Repaint = Arc::new(repaint);
    let (home, kept, damaged) = config::load_home();
    let shared = Arc::new(Mutex::new(Shared { home, kept: Some(kept), note: damaged.then_some(Note::Damaged), ..Default::default() }));
    let cinema = Cinema { tx, shared, repaint, poke, look, front: Arc::new(AtomicBool::new(true)), page: Default::default(), sync_box: sync_box.clone() };
    let paired = cinema.shared().home.bridges.clone();
    for paired in paired {
        let handle = cinema.bridge(paired);
        cinema.shared().bridges.push(handle);
    }
    cinema.know_wiz();
    let wire = Arc::new(Mutex::new(()));
    let watcher = (cinema.clone(), wire.clone());
    std::thread::spawn(move || watch(&watcher.0, &poked, &watcher.1));
    let looker = cinema.clone();
    std::thread::spawn(move || look_around(&looker, &asked));
    let mut director = Director { cinema: cinema.clone(), rx, sync_box, wire, queue: VecDeque::new(), stop: false, film: None, leads: None, ended: None, away: None, lost: None, area: String::new(), restarted: None, synced: UNIX_EPOCH, under_way: None, place: Whereabouts::new() };
    std::thread::spawn(move || director.run());
    cinema
}

/// Switches nothing and asks nobody.
#[cfg(debug_assertions)]
pub fn demo() -> Cinema {
    Cinema { tx: channel().0, shared: Default::default(), repaint: Arc::new(|| ()), poke: channel().0, look: channel().0, front: Default::default(), page: Default::default(), sync_box: worker::demo(Status::default()) }
}

#[cfg(test)]
impl Cinema {
    /// Gives what this one is asked for from now on.
    pub fn listen(&mut self) -> Receiver<Cmd> {
        let (tx, rx) = channel();
        self.tx = tx;
        rx
    }

    /// A made-up Bridge is there, and `state` of what has to be done about it.
    pub fn lists(&self, state: Need) {
        self.shows(Found::Bridge { about: bridge::About { name: "Bridge".into(), id: "a".into() }, host: "127.0.0.1:9".into() }, state);
    }

    pub fn shows(&self, what: Found, state: Need) {
        self.shared().open.push(Open { state, ..Open::new(what, false) });
    }
}

/// Puts a device where its type is switched on.
fn put(h: &mut config::Home, d: Device) {
    let order = |r: Role| Role::ALL.iter().position(|a| *a == r);
    let at = h.devices.iter().position(|o| order(o.role) > order(d.role)).unwrap_or(h.devices.len());
    h.devices.insert(at, d);
}

/// The device at this address is something else than was thought. With another type it gets another place. Nothing happens when it was taken
/// out in the meantime.
fn correct(h: &mut config::Home, host: &str, change: impl FnOnce(&Device) -> Device) {
    let Some(at) = h.devices.iter().position(|d| d.host == host && d.kind != Kind::SyncBox) else { return };
    let new = change(&h.devices[at]);
    if new.role == h.devices[at].role {
        h.devices[at] = new;
    } else {
        h.devices.remove(at);
        put(h, new);
    }
}

/// Asks the devices for their state now and then, but never while they are being switched.
fn watch(cinema: &Cinema, poked: &Receiver<()>, wire: &Mutex<()>) {
    loop {
        let (devices, own) = {
            let s = cinema.shared();
            (s.home.devices.clone(), s.home.identity.clone())
        };
        for d in devices.iter().filter(|d| d.kind != Kind::SyncBox) {
            let _one_at_a_time = wire.lock().unwrap();
            if cinema.shared().running.is_some() {
                break;
            }
            let moves = cinema.shared().moves;
            let ask = || d.power(own.as_ref()).map_or_else(State::from, State::from);
            let mut state = ask();
            // One refusal says little: a television refuses now and then while it starts.
            if state == State::Forgot && cinema.shared().states.get(&d.host) != Some(&State::Forgot) {
                std::thread::sleep(Duration::from_secs(1));
                state = ask();
            }
            if state == State::Silent && d.is_player() {
                state = d.as_player().power(None).map_or_else(State::from, State::from);
                // Somebody may have changed something about it since the round has begun.
                cinema.edit(|h| correct(h, &d.host, |now| if now.kind == d.kind { now.as_player() } else { now.clone() }));
            }
            let mut s = cinema.shared();
            if s.running.is_none() && s.moves == moves {
                s.states.insert(d.host.clone(), state);
            }
        }
        cinema.change(|s| s.asked = Some(SystemTime::now()));
        loop {
            match poked.recv_timeout(Duration::from_secs(20)) {
                Err(RecvTimeoutError::Disconnected) => return,
                // Nobody looks: a television should be left alone in its standby.
                Err(RecvTimeoutError::Timeout) if rest::rests() || !cinema.front.load(Ordering::Relaxed) && !cinema.shared().alone => {}
                _ => break,
            }
        }
        while poked.try_recv().is_ok() {}
    }
}

/// How often in a row the app looks around: not every answer arrives.
const ROUNDS: u32 = 3;
/// How long something is offered that does not announce itself.
const STALE: Duration = Duration::from_secs(900);
/// How long something is offered that has announced itself and does so no more: in a weak wireless network single answers are lost.
const MISSING: Duration = Duration::from_secs(30);
/// How long the app waits for a button or a code.
const WAITING: Duration = Duration::from_secs(300);
/// How long a device may be silent while it is being paired.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

/// Looks at the start, whenever the window gets the attention, and all the time while somebody looks at the page with the devices.
fn look_around(cinema: &Cinema, asked: &Receiver<()>) {
    // After the start the network may still be coming up, and then nobody answers.
    let mut more = 5;
    let mut round = 0;
    loop {
        let answered = !rest::rests() && cinema.look();
        round += 1;
        more = if answered || rest::rests() { 0 } else { more };
        let pause = if round < ROUNDS {
            Duration::from_millis(700)
        } else if cinema.page.load(Ordering::Relaxed) && cinema.front.load(Ordering::Relaxed) && !rest::rests() {
            Duration::from_secs(3)
        } else if more > 0 {
            more -= 1;
            Duration::from_secs(5)
        } else {
            Duration::MAX
        };
        let poked = if pause == Duration::MAX { asked.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { asked.recv_timeout(pause) };
        match poked {
            Ok(()) => round = 0,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while asked.try_recv().is_ok() {}
    }
}

/// Asks once a second until the button was pressed. `None` when it was not, when somebody has stopped it, or when the device refuses or
/// has not answered for a while. `ready` is told that the device waits for its button.
fn button<T>(stop: &AtomicBool, ready: impl Fn(), ask: impl Fn() -> Result<Option<T>, Error>) -> Option<T> {
    let start = Instant::now();
    let mut answered = start;
    while start.elapsed() < WAITING && answered.elapsed() < SILENT && !stop.load(Ordering::Relaxed) {
        match ask() {
            Ok(Some(t)) => return Some(t),
            Ok(None) => {
                if answered == start {
                    ready();
                }
                answered = Instant::now();
            }
            Err(Error::Refused(_)) => return None,
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    None
}

impl Cinema {
    pub fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    /// Whether the window has the attention of the user.
    pub fn front(&self, now: bool) {
        if !self.front.swap(now, Ordering::Relaxed) && now {
            let _ = self.refresh(); // the next change tries again
            let _ = self.poke.send(());
            let _ = self.look.send(());
            self.fresh();
        }
    }

    /// Whether somebody looks at the page with the devices. When it is left, what was just paired takes its place among the others.
    pub fn devices_shown(&self, now: bool) {
        let before = self.page.swap(now, Ordering::Relaxed);
        if now && !before {
            let _ = self.look.send(());
        } else if before && !now {
            self.change(|s| {
                s.open.retain(|o| o.state != Need::Done);
                s.open.iter_mut().filter(|o| o.state == Need::Missed).for_each(Open::stop);
                if s.search == Search::Done {
                    s.search = Search::Never;
                }
            });
        }
    }

    /// Something is still being switched, or lamps are coming back.
    pub fn busy(&self) -> bool {
        let s = self.shared();
        s.running.is_some() || s.ending || s.bridges.iter().any(|b| b.shared().busy())
    }

    fn change(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.shared());
        (self.repaint)();
    }

    /// Changes the settings and keeps them.
    pub fn edit(&self, f: impl FnOnce(&mut config::Home)) {
        let known = self.refresh();
        self.change(|s| {
            f(&mut s.home);
            match known.and_then(|()| config::save_home(&s.home)) {
                Ok(kept) => s.kept = s.kept.is_some().then_some(kept),
                Err(e) => {
                    eprintln!("cannot save the devices: {e}");
                    s.note = Some(Note::CannotSave);
                }
            }
        });
    }

    /// Takes over what another window of the app has paired, changed or removed, so that this one never writes over it.
    fn refresh(&self) -> std::io::Result<()> {
        let (missing, wiz): (Vec<bridge::Paired>, bool) = {
            let mut s = self.shared();
            let Some(known) = &s.kept else { return Ok(()) };
            let Some((home, kept)) = config::newer_home(known)? else { return Ok(()) };
            let before = std::mem::replace(&mut s.home, home);
            s.kept = Some(kept);
            let Shared { home, bridges, open, .. } = &mut *s;
            open.retain(|o| o.state != Need::New || !is_paired(home, &o.what));
            bridges.retain(|b| {
                if b.id == wiz::ID {
                    return true;
                }
                let stays = home.bridges.iter().find(|p| p.id == b.id);
                match stays {
                    None => b.send(bridge::Cmd::End),
                    Some(p) if before.bridges.iter().any(|o| o.id == p.id && o.key != p.key) => b.send(bridge::Cmd::Paired(p.clone())),
                    Some(_) => {}
                }
                stays.is_some()
            });
            (home.bridges.iter().filter(|p| !bridges.iter().any(|b| b.id == p.id)).cloned().collect(), home.wiz != before.wiz)
        };
        for paired in missing {
            let handle = self.bridge(paired);
            self.take_in(handle);
        }
        if wiz {
            self.know_wiz();
        }
        (self.repaint)();
        Ok(())
    }

    pub fn tell(&self, note: Note) {
        self.change(|s| s.note = Some(note));
    }

    fn bridge(&self, paired: bridge::Paired) -> bridge::Handle {
        let (id, cinema, repaint) = (paired.id.clone(), self.clone(), self.repaint.clone());
        let moved = move |host: &str| {
            cinema.edit(|h| h.bridges.iter_mut().filter(|b| b.id == id).for_each(|b| b.host = host.into()));
        };
        bridge::start(paired, move || repaint(), moved)
    }

    fn take_in(&self, handle: bridge::Handle) {
        self.change(|s| {
            handle.send(bridge::Cmd::Watch(s.eyes));
            s.bridges.push(handle);
        });
    }

    /// The thread for the WiZ lamps gets those of the settings. Without any there is none.
    fn know_wiz(&self) {
        let mut s = self.shared();
        let Shared { home, bridges, eyes, .. } = &mut *s;
        let lamps = home.wiz.clone();
        match bridges.iter().position(|b| b.id == wiz::ID) {
            Some(at) if lamps.is_empty() => bridges.remove(at).send(bridge::Cmd::End),
            Some(at) => bridges[at].send(bridge::Cmd::Lamps(lamps)),
            None if lamps.is_empty() => {}
            None => {
                let repaint = self.repaint.clone();
                let handle = wiz::start(lamps, move || repaint());
                handle.send(bridge::Cmd::Watch(*eyes));
                bridges.push(handle);
            }
        }
    }

    /// WiZ lamps need no pairing: they are there as soon as they are found.
    fn add_wiz(&self, found: Vec<wiz::Lamp>) {
        let new = found.iter().any(|f| !self.shared().home.wiz.iter().any(|l| l.id == f.id));
        self.shared().new_lamps = new;
        if found.is_empty() {
            return;
        }
        self.edit(|h| {
            for f in found {
                match h.wiz.iter_mut().find(|l| l.id == f.id) {
                    // Without the router's help it keeps the name it had.
                    Some(l) => *l = wiz::Lamp { film: l.film, name: if f.name == wiz::plain_name(&f.id) { l.name.clone() } else { f.name }, ..f },
                    None => h.wiz.push(f),
                }
            }
            h.wiz.sort_by_key(|l| l.name.to_lowercase());
        });
        self.know_wiz();
    }

    /// Whether these WiZ lamps, or all, go off during a film.
    pub fn wiz_in_films(&self, id: Option<&str>, off: bool) {
        self.edit(|h| h.wiz.iter_mut().filter(|l| id.is_none_or(|id| l.id == id)).for_each(|l| l.film = off));
        self.know_wiz();
    }

    /// Without the WiZ lamps, until the next search.
    pub fn remove_wiz(&self) {
        self.edit(|h| h.wiz.clear());
        self.know_wiz();
    }

    /// Every lamp goes off, but no plug and no other device. A film ends with it, because its lamps are lit too.
    pub fn all_off(&self) {
        self.end_sync();
        // Whoever opens the window and presses at once shall find the lamps again as they were now, not as they were hours ago.
        let old = |c: &Self| c.shared().bridges.iter().any(|b| b.shared().is_old());
        if !old(self) {
            return self.darken_all();
        }
        let cinema = self.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            while old(&cinema) && start.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(30));
            }
            cinema.darken_all();
        });
    }

    /// Right after the window was opened the box has not answered yet. Then its film ends as soon as it does.
    fn end_sync(&self) {
        let end = |c: &Self| c.sync_box.send(worker::Cmd::Set(json!({"syncActive": false})));
        if self.shared().running == Some(true) {
            self.send(Cmd::Cancel);
            return end(self);
        }
        let sync = |c: &Self| {
            let b = c.sync_box.shared();
            let fresh = b.phase == worker::Phase::Ready && !b.old && b.read.is_some_and(|t| t.elapsed().is_ok_and(|t| t < Duration::from_secs(10)));
            if b.host.is_none() { Some(false) } else { b.status.as_ref().filter(|_| fresh).map(|s| s.execution.sync_active) }
        };
        let cinema = self.clone();
        match sync(self) {
            Some(true) => end(self),
            Some(false) => {}
            None => drop(std::thread::spawn(move || {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(10) && cinema.shared().running != Some(true) {
                    match sync(&cinema) {
                        Some(true) => return end(&cinema),
                        Some(false) => return,
                        None => std::thread::sleep(Duration::from_millis(100)),
                    }
                }
            })),
        }
    }

    fn darken_all(&self) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let s = self.shared();
        let lit: usize = s.bridges.iter().map(|b| b.shared().lit().len()).sum();
        // A short light at night does not take the place of what was lit in the evening.
        let evening = |since: u64| s.bridges.iter().any(|b| { let b = b.shared(); !b.before.film && b.before.all.as_ref().is_some_and(|all| all.0 == since) });
        let kept = s.kept_light().is_some_and(|(since, lamps)| now.saturating_sub(since) < NIGHT && lit < lamps && evening(since));
        // Each of them looks once more before it switches. Without anything lit the note from before stays.
        s.bridges.iter().for_each(|b| b.send(bridge::Cmd::AllOff((!kept).then_some(now))));
    }

    /// The lamps as they were before everything went off.
    pub fn again(&self) {
        let s = self.shared();
        let Some((newest, _)) = s.kept_light() else { return };
        for b in &s.bridges {
            // What another Bridge has from an earlier time must not be offered next.
            let all = b.shared().before.all.take_if(|(since, _)| *since != newest);
            if all.is_some() {
                continue;
            }
            let all = b.shared().before.all.clone();
            if let Some((since, lamps)) = all {
                b.send(bridge::Cmd::Again(since, lamps));
            }
        }
    }

    /// Tells the Bridges what their lamps are looked at for.
    pub fn watch(&self, eyes: bridge::Eyes) {
        let mut s = self.shared();
        if s.eyes != eyes {
            s.eyes = eyes;
            s.bridges.iter().for_each(|b| b.send(bridge::Cmd::Watch(eyes)));
        }
    }

    pub fn lamps(&self, cmd: impl Fn() -> bridge::Cmd) {
        self.shared().bridges.iter().for_each(|b| b.send(cmd()));
    }

    /// Rooms may have changed in another app: while somebody looks at the lamps, everything is read once more.
    pub fn fresh(&self) {
        if self.shared().eyes == bridge::Eyes::Lights {
            self.lamps(|| bridge::Cmd::Watch(bridge::Eyes::Lights));
        }
    }

    /// Looks who announces itself, and lists what is not paired. Gives whether anybody has answered.
    fn look(&self) -> bool {
        let boxed = self.sync_box.shared().host.clone();
        let (listed, known, moves) = {
            let s = self.shared();
            let known = s.home.bridges.iter().map(|b| &b.host).chain(s.home.devices.iter().map(|d| &d.host)).chain(&s.home.hidden).chain(&boxed);
            (s.open.iter().map(|o| &o.what).chain(&s.unwanted).cloned().collect::<Vec<_>>(), known.cloned().collect::<Vec<_>>(), s.moves)
        };
        let (found, there) = devices::look(&listed, &known);
        let answered = !there.is_empty();
        if self.announced(there, moves) {
            self.sort_in(found, false, false);
        }
        answered
    }

    /// Keeps who has announced itself. False when that was in another network.
    fn announced(&self, there: Vec<Service>, moves: u32) -> bool {
        let mut s = self.shared();
        if s.moves == moves {
            s.there = there;
        }
        s.moves == moves
    }

    /// A box that is paired and answers is enough. One that is only silent for a moment is found again by itself.
    fn has_box(&self) -> bool {
        let b = self.sync_box.shared();
        b.host.is_some() && !b.gone
    }

    /// Asks everybody in the home network, or only at one address.
    pub fn search(&self, host: Option<String>) {
        self.change(|s| (s.search, s.note) = (Search::Running, None));
        let cinema = self.clone();
        std::thread::spawn(move || {
            let typed = host.is_some();
            let moves = cinema.shared().moves;
            let (found, lamps) = match host {
                Some(h) => {
                    let (found, lamp) = devices::identify(&h);
                    (found, lamp.into_iter().collect())
                }
                None => {
                    let (found, there, lamps) = devices::search();
                    if cinema.announced(there, moves) { (found, lamps) } else { (vec![], vec![]) }
                }
            };
            cinema.add_wiz(lamps);
            cinema.shared().unwanted.clear();
            // Whoever searches wants to see again what was refused before.
            if cinema.shared().home.hidden.iter().any(|h| found.iter().any(|f| f.id() == h)) {
                cinema.edit(|h| h.hidden.retain(|h| !found.iter().any(|f| f.id() == h)));
            }
            cinema.sort_in(found, true, typed);
            cinema.change(|s| s.search = Search::Done);
            let _ = cinema.poke.send(());
        });
    }

    /// Lists what was found and is not paired. `searched`: the user has asked for it, `typed` with an address.
    fn sort_in(&self, found: Vec<Found>, searched: bool, typed: bool) {
        let has_box = self.has_box();
        let (devices, states, own, there, mut new) = {
            let mut s = self.shared();
            let (mut new, hidden): (Vec<Found>, Vec<Found>) = found.iter().cloned().partition(|f| !s.home.hidden.iter().any(|h| h == f.id()));
            for f in hidden.into_iter().filter(|f| matches!(f, Found::Bridge { .. })) {
                if !s.unwanted.contains(&f) {
                    s.unwanted.push(f);
                }
            }
            new.retain(|f| !(has_box && matches!(f, Found::SyncBox { .. })));
            (s.home.devices.clone(), s.states.clone(), s.home.identity.clone(), s.there.clone(), new)
        };
        // The router may have given a known device another address. A typed address says nothing about the others.
        let mut moved: Vec<(String, String)> = vec![];
        for f in new.iter().filter(|_| !typed) {
            let Found::Device(d) = f else { continue };
            let seen = |o: &Device| there.iter().any(|s| o.says(s)) || found.iter().any(|f| matches!(f, Found::Device(d) if d.host == o.host && d.kind == o.kind));
            let quiet = |o: &&Device| o.kind == d.kind && o.name == d.name && (d.kind == Kind::AndroidTv || !seen(o)) && !moved.iter().any(|m| m.0 == o.host);
            if devices.iter().any(|o| o.host == d.host && o.kind == d.kind && o.name == d.name) {
                continue;
            }
            let Some(old) = devices.iter().find(quiet) else { continue };
            let same = if d.kind == Kind::AndroidTv {
                // Its certificate proves it. A guest may bring one with the same name. The own one is not there while it answers elsewhere.
                (searched || !matches!(states.get(&old.host), Some(State::On | State::Off)))
                    && matches!(Device { host: d.host.clone(), ..old.clone() }.power(own.as_ref()), Ok(_) | Err(Error::NotPaired))
            } else {
                searched // nothing proves it, so only somebody who has searched gets it
            };
            if same {
                moved.push((old.host.clone(), d.host.clone()));
            }
        }
        // No address for two of them: who does not move away keeps it.
        while let Some(at) = moved.iter().position(|m| devices.iter().any(|o| o.host == m.1 && !moved.iter().any(|x| x.0 == o.host))) {
            moved.remove(at);
        }
        if !moved.is_empty() {
            self.edit(|h| h.devices.iter_mut().for_each(|d| if let Some(m) = moved.iter().find(|m| m.0 == d.host) { d.host = m.1.clone() }));
        }
        let mut s = self.shared();
        let before = s.open.len();
        let Shared { home, open, .. } = &mut *s;
        new.retain(|f| !is_paired(home, f));
        // It may have been listed before its certificate was there.
        open.retain(|o| o.lost || !matches!(o.state, Need::New | Need::Missed) || !is_paired(home, &o.what));
        let mut changed = false;
        for o in &mut s.open {
            let again = found.iter().find(|f| f.id() == o.what.id());
            if let Some(f) = again {
                (o.seen, o.missed) = (SystemTime::now(), 0);
                o.announced |= !searched;
                if o.pairing.is_none() && !o.lost && o.what != *f {
                    (o.what, changed) = (f.clone(), true);
                }
            } else if !searched {
                o.missed += 1;
            }
        }
        s.open.retain(|o| !o.is_gone());
        for f in new {
            if !s.open.iter().any(|o| o.what.id() == f.id() || o.what.host() == f.host()) {
                s.open.push(Open { announced: !searched, typed, ..Open::new(f, false) });
                changed = true;
            }
        }
        if changed || s.open.len() != before {
            drop(s);
            (self.repaint)();
        }
    }

    /// Lists what was paired and does not know the app any more, `sync_box` with its address if it is one of them.
    pub fn notice(&self, sync_box: Option<String>) {
        let has_box = self.has_box();
        let mut s = self.shared();
        let Shared { home, bridges, states, open, far, .. } = &mut *s;
        let refused = |id: &str| bridges.iter().any(|b| b.id == id && b.shared().phase.is_forgotten(*far));
        let mut lost: Vec<Found> = sync_box.map(|host| Found::SyncBox { host }).into_iter().collect();
        lost.extend(home.bridges.iter().filter(|b| refused(&b.id)).map(|b| Found::Bridge { about: bridge::About { name: b.name.clone(), id: b.id.clone() }, host: b.host.clone() }));
        lost.extend(home.devices.iter().filter(|d| !*far && states.get(&d.host) == Some(&State::Forgot)).map(|d| Found::Device(d.clone())));
        open.retain(|o| !(o.lost && matches!(o.state, Need::Forgot | Need::Missed)) || lost.iter().any(|f| f.id() == o.what.id()));
        // The own one is there again, perhaps at another address.
        open.retain(|o| !(has_box && o.state == Need::New && matches!(o.what, Found::SyncBox { .. })));
        for f in lost {
            match open.iter_mut().find(|o| o.what.id() == f.id()) {
                Some(o) if o.state == Need::New => *o = Open::new(f, true),
                Some(_) => {}
                None => {
                    let at = open.iter().position(|o| !o.lost).unwrap_or(open.len());
                    open.insert(at, Open::new(f, true));
                }
            }
        }
    }

    fn insert(&self, d: Device, typed: bool) {
        // One of the same name that is silent and announces itself no more is this one, at another address.
        let old = {
            let s = self.shared();
            let kind = |o: &Device| o.kind == d.kind || o.kind == Kind::AndroidTv && d.kind == Kind::Dune; // earlier versions took a player for a television
            let same = |o: &&Device| kind(o) && o.name == d.name && s.states.get(&o.host) == Some(&State::Silent) && !s.there.iter().any(|s| o.says(s));
            let known = s.home.devices.iter().any(|o| o.host == d.host);
            s.home.devices.iter().find(same).filter(|_| !known && !typed && d.kind != Kind::AndroidTv).map(|o| o.host.clone())
        };
        self.edit(|h| {
            // Paired once more: its place, its pause and whether it takes part stay.
            if let Some(o) = h.devices.iter_mut().find(|o| o.host == d.host || old.as_ref() == Some(&o.host)) {
                let role = if o.kind == d.kind { o.role } else { d.role }; // somebody may have corrected it
                o.becomes(role);
                *o = Device { role, pause: o.pause, takes_part: o.takes_part, ..d };
                return;
            }
            put(h, d);
        });
    }

    /// The user says what this is.
    pub fn is_a(&self, host: &str, role: Role) {
        self.edit(|h| {
            correct(h, host, |d| {
                let mut new = d.clone();
                new.becomes(role);
                new
            })
        });
    }

    /// Pairs with everything that is open, or only with these.
    pub fn add_all(&self, only: Option<&[String]>) {
        let all: Vec<Found> = {
            let s = self.shared();
            let these = |ids: &[String]| s.open.iter().filter(|o| !o.waits() && o.state != Need::Done && ids.iter().any(|id| id == o.what.id())).collect();
            only.map_or_else(|| s.together(), these).into_iter().map(|o| o.what.clone()).collect()
        };
        all.into_iter().for_each(|f| self.add(f));
    }

    /// Pairs with this one. The others go on meanwhile. Sync Box and Bridge wait for their button, a television for its code.
    pub fn add(&self, found: Found) {
        let (code, codes) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.change(|s| {
            s.note = None;
            // Only one of them can show the code that is typed in here.
            s.open.iter_mut().filter(|o| o.waits() && (o.what.id() == found.id() || o.what.is_tv() && found.is_tv())).for_each(Open::stop);
            let at = s.open.iter().position(|o| o.what.id() == found.id()).unwrap_or_else(|| {
                s.open.push(Open::new(found.clone(), false));
                s.open.len() - 1
            });
            (s.open[at].state, s.open[at].pairing) = (Need::Now(Step::Preparing), Some(Pairing { code, stop: stop.clone() }));
        });
        let cinema = self.clone();
        std::thread::spawn(move || {
            let waits = || cinema.step(&stop, Step::Button);
            match found {
                Found::SyncBox { host } => {
                    let client = api::Client::new(&host, None, None);
                    let made = button(&stop, waits, || client.register());
                    cinema.added(&stop, made, |r| {
                        let new = config::Config { host, token: r.token, cert_sha256: client.certificate(), registration: r.id };
                        // On the disk before the window says so: the thread of the box may still be waiting for the old one.
                        if let Err(e) = config::save(&new) {
                            eprintln!("cannot save the pairing: {e}");
                            cinema.tell(Note::CannotSave);
                        }
                        cinema.sync_box.send(worker::Cmd::Paired(new));
                    });
                }
                Found::Bridge { about, host } => {
                    let client = bridge::Client::new(&host, None, None);
                    let key = button(&stop, waits, || client.register());
                    // Another Bridge may have this address by now. Then it takes the place of the one that was there.
                    let now = client.about().unwrap_or_else(|_| about.clone());
                    cinema.added(&stop, key, |key| {
                        if now.id != about.id {
                            cinema.change(|s| if let Some(o) = of(s, &stop) { o.what = Found::Bridge { about: now.clone(), host: host.clone() } });
                            cinema.end_bridge(&about.id, Some(&host));
                        }
                        cinema.add_bridge(bridge::Paired { id: now.id, name: now.name, host, key, cert_sha256: client.certificate() });
                    });
                }
                Found::Device(d) if d.kind == Kind::AndroidTv => {
                    let cert = cinema.code_of(&d, &stop, &codes);
                    cinema.added(&stop, cert.ok(), |cert| {
                        cinema.shared().states.insert(d.host.clone(), State::Unclear); // it was perhaps the one that had forgotten the app
                        cinema.insert(Device { cert_sha256: Some(cert), ..d }, false);
                    });
                }
                Found::Device(d) => {
                    let typed = of(&mut cinema.shared(), &stop).is_some_and(|o| o.typed);
                    cinema.added(&stop, Some(()), |()| cinema.insert(d.clone(), typed));
                    if d.sleeps_too_deep() {
                        cinema.tell(Note::TooDeep(d.name));
                    }
                }
            }
        });
    }

    fn add_bridge(&self, paired: bridge::Paired) {
        self.edit(|h| match h.bridges.iter_mut().find(|b| b.id == paired.id) {
            Some(b) => *b = paired.clone(),
            None => h.bridges.push(paired.clone()),
        });
        // Only now it is certain whether another window has brought it here already.
        let known = self.shared().bridges.iter().find(|b| b.id == paired.id).cloned();
        match known {
            Some(known) => known.send(bridge::Cmd::Paired(paired)),
            None => {
                let handle = self.bridge(paired);
                self.take_in(handle);
            }
        }
    }

    /// Lets the television show its code, and gives its certificate when the right one was typed in.
    fn code_of(&self, d: &Device, stop: &Arc<AtomicBool>, codes: &Receiver<String>) -> Result<String, Error> {
        let mut pairing = androidtv::Pairing::start(&d.host, &self.identity()?)?;
        self.step(stop, Step::Code { wrong: false });
        let end = Instant::now() + WAITING;
        while !stop.load(Ordering::Relaxed) && Instant::now() < end {
            if let Ok(code) = codes.recv_timeout(Duration::from_millis(300)) {
                match pairing.finish(&code)? {
                    Some(cert) => return Ok(cert),
                    None => self.step(stop, Step::Code { wrong: true }),
                }
            }
        }
        Err(Error::Busy)
    }

    /// Certificate and key of this app, made when they are needed for the first time.
    fn identity(&self) -> Result<Identity, Error> {
        if let Some(own) = self.shared().home.identity.clone() {
            return Ok(own);
        }
        let own = Identity::new().map_err(Error::Refused)?;
        // Another television may have needed them at the same time.
        self.edit(|h| h.identity = h.identity.take().or(Some(own)));
        self.shared().home.identity.clone().ok_or(Error::NotPaired)
    }

    fn step(&self, stop: &Arc<AtomicBool>, step: Step) {
        self.change(|s| {
            if let Some(o) = of(s, stop) {
                o.state = Need::Now(step);
            }
        });
    }

    /// The end of a pairing. One that was stopped in the meantime changes nothing any more.
    fn added<T>(&self, stop: &Arc<AtomicBool>, result: Option<T>, keep: impl FnOnce(T)) {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let ok = result.is_some();
        result.map(keep);
        // Somebody who looks at the devices sees there how it has ended.
        let looks = self.page.load(Ordering::Relaxed);
        let mut id = None;
        self.change(|s| {
            if let Some(o) = of(s, stop) {
                o.stop();
                id = Some(o.what.id().to_owned());
                if ok || looks {
                    o.state = if ok { Need::Done } else { Need::Missed };
                }
            }
            s.open.retain(|o| looks || o.state != Need::Done);
        });
        // It is wanted now: should it forget the app one day, the user has to know.
        if let Some(id) = id.filter(|id| ok && { let h = &self.shared().home; h.quiet.contains(id) || h.hidden.contains(id) }) {
            self.edit(|h| [&mut h.quiet, &mut h.hidden].into_iter().for_each(|l| l.retain(|o| *o != id)));
        }
        let _ = self.poke.send(());
    }

    pub fn code(&self, code: String) {
        if let Some(p) = self.shared().open.iter().find(|o| matches!(o.state, Need::Now(Step::Code { .. }))).and_then(|o| o.pairing.as_ref()) {
            let _ = p.code.send(code);
        }
    }

    pub fn close_note(&self) {
        self.change(|s| s.note = None);
    }

    /// Ends the pairing with this one, or all of them.
    pub fn stop_pairing(&self, id: Option<&str>) {
        self.change(|s| s.open.iter_mut().filter(|o| o.waits() && id.is_none_or(|id| o.what.id() == id)).for_each(Open::stop));
    }

    /// This one is not wanted.
    pub fn hide(&self, id: &str) {
        self.edit(|h| h.hide(id));
        self.change(|s| s.open.retain(|o| o.what.id() != id));
    }

    /// The pages for every day shall not speak of these any more.
    pub fn be_quiet(&self, ids: Vec<String>) {
        self.edit(|h| {
            h.quiet.retain(|q| !ids.contains(q));
            h.quiet.extend(ids.iter().cloned());
        });
    }

    pub fn remove(&self, host: &str) {
        self.edit(|h| {
            h.devices.retain(|d| d.host != host || d.kind == Kind::SyncBox);
            h.hide(host); // else it would be offered again at once
        });
        self.change(|s| {
            s.states.remove(host);
            s.open.retain(|o| o.what.id() != host);
        });
    }

    pub fn remove_bridge(&self, id: &str) {
        self.end_bridge(id, None);
        self.change(|s| s.open.retain(|o| o.what.id() != id));
    }

    /// The user does not want it any more, or another one is at its address `at`. If it has gone to another address meanwhile, it stays.
    fn end_bridge(&self, id: &str, at: Option<&str>) {
        // In this order, because what another window has written may bring it back for a moment.
        self.edit(|h| {
            h.bridges.retain(|b| b.id != id || at.is_some_and(|at| b.host != at));
            if at.is_none() {
                h.hide(id);
            }
        });
        self.change(|s| {
            if at.is_none() || !s.home.bridges.iter().any(|b| b.id == id) {
                s.bridges.iter().filter(|b| b.id == id).for_each(|b| b.send(bridge::Cmd::End));
                s.bridges.retain(|b| b.id != id);
            }
        });
    }
}

/// The one that is being paired by whoever listens to this.
fn of<'a>(s: &'a mut Shared, stop: &Arc<AtomicBool>) -> Option<&'a mut Open> {
    s.open.iter_mut().find(|o| o.pairing.as_ref().is_some_and(|p| Arc::ptr_eq(&p.stop, stop)))
}

/// Everything but the Sync Box, whose pairing is kept elsewhere.
fn is_paired(home: &config::Home, f: &Found) -> bool {
    match f {
        Found::Bridge { about, .. } => home.bridges.iter().any(|b| b.id == about.id),
        Found::Device(d) => home.devices.iter().any(|o| o.host == d.host),
        Found::SyncBox { .. } => false,
    }
}

/// How long sync has to be off before the lamps come back, when the app has not ended it: a change of the picture format
/// interrupts sync for up to eleven seconds.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 20 });
/// How long the box may be silent during a film before that counts as its end.
const GONE: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 120 });
/// How long after the end of a film the lamps around the television still come back.
const RECENT: Duration = Duration::from_secs(600);
/// So long what was lit in the evening is not replaced by a light that was on only shortly (seconds).
const NIGHT: u64 = 8 * 3600;
/// How long the box may be without its Bridge and without a picture before the app does something.
const LOST: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

/// How long the own address has to stay as it is before it counts: a phone changes it when it wakes up.
const SETTLED: Duration = Duration::from_secs(4);
/// How long the devices are looked for at new addresses when they still announce themselves: the router may be a new one.
const NEW_ROUTER: Duration = Duration::from_secs(30);

/// Whether a paired Bridge, television or amplifier announces itself with this, at whatever address.
fn names(home: &config::Home, s: &Service) -> bool {
    let bridge = |id: &str| id.get(10..).is_some_and(|end| s.name.to_uppercase().ends_with(&end.to_uppercase()));
    match s.kind.as_str() {
        "_hue._tcp" => home.bridges.iter().any(|b| bridge(&b.id)),
        "_androidtvremote2._tcp" => home.devices.iter().any(|d| d.kind == Kind::AndroidTv && d.name == s.name),
        "_slactrl._tcp" => home.devices.iter().any(|d| d.kind == Kind::Lyngdorf),
        _ => false,
    }
}

/// Judges by the own address whether this device is where the paired ones are.
struct Whereabouts {
    /// The own address on the way to each of them, as it was last.
    own: BTreeMap<Ipv4Addr, Ipv4Addr>,
    net: Net,
    /// Since when it is like this.
    since: Instant,
    /// One of them has answered since then, so this network leads to them all the same.
    answered: bool,
    /// One of them has announced itself since then.
    announced: bool,
}

/// What has changed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Moved {
    /// The own address, in the same network.
    Within,
    Elsewhere,
    /// Perhaps only theirs: the first look shows another network than the one they were in.
    Theirs,
}

impl Whereabouts {
    fn new() -> Self {
        Self { own: BTreeMap::new(), net: Net::Home, since: Instant::now(), answered: false, announced: false }
    }

    /// `ways`: the own address on the way to each of the paired devices, `None` where there is none. Gives whether the connections from
    /// before are of use no more.
    fn go(&mut self, ways: &BTreeMap<Ipv4Addr, Option<Ipv4Addr>>, now: Instant) -> Option<Moved> {
        let net = if !ways.is_empty() && ways.values().all(Option::is_none) {
            Net::Nowhere
        } else if !ways.is_empty() && ways.iter().all(|(to, own)| own.is_none_or(|own| !net::same_net(own, *to))) {
            Net::Elsewhere
        } else {
            Net::Home
        };
        let own: BTreeMap<_, _> = ways.iter().filter_map(|(to, own)| Some((*to, (*own)?))).collect();
        let before = |to| self.own.get(to).copied();
        let moved = if own.iter().any(|(to, own)| before(to).is_some_and(|b| !net::same_net(b, *own))) {
            Some(Moved::Elsewhere)
        } else if own.iter().any(|(to, own)| before(to).is_some_and(|b| b != *own)) || self.net == Net::Nowhere && net != Net::Nowhere {
            Some(Moved::Within)
        } else if self.own.is_empty() && net == Net::Elsewhere {
            Some(Moved::Theirs)
        } else {
            None
        };
        if moved.is_some() || net != self.net {
            (self.net, self.since, self.answered, self.announced) = (net, now, false, false);
        }
        // Without a network the last address stays in mind.
        if !ways.is_empty() {
            self.own.retain(|to, _| ways.contains_key(to));
        }
        self.own.extend(own);
        moved
    }

    /// What the paired devices say to it: whether one has answered, and whether one announces itself. Gives what is certain by now.
    fn hear(&mut self, answered: bool, announced: bool, now: Instant) -> Net {
        self.answered |= answered && self.net != Net::Nowhere;
        self.announced |= announced;
        let long = now.saturating_duration_since(self.since);
        let certain = long >= if self.announced && self.net == Net::Elsewhere { NEW_ROUTER } else { SETTLED };
        if certain && !self.answered { self.net } else { Net::Home }
    }

    fn far(&self) -> bool {
        self.net != Net::Home && !self.answered
    }
}

/// The thread that switches.
struct Director {
    cinema: Cinema,
    rx: Receiver<Cmd>,
    sync_box: worker::Handle,
    /// Held while a device is spoken to: some take only one connection.
    wire: Arc<Mutex<()>>,
    queue: VecDeque<Cmd>,
    /// The running sequence shall end.
    stop: bool,
    /// Whether the lamps are as they should be during a film. Unknown right after the start.
    film: Option<bool>,
    /// Since when sync is off, although nobody has said so here.
    ended: Option<Instant>,
    /// Since when neither the box nor a Bridge answers.
    away: Option<Instant>,
    /// Since when the box is without its Bridge, and whether something was done about it.
    lost: Option<(Instant, bool)>,
    /// The last area with which everything worked.
    area: String,
    restarted: Option<Instant>,
    /// The device that has told last that a film without the Sync Box goes on.
    leads: Option<String>,
    /// When sync was last seen running, by the clock on the wall: the computer may have slept.
    synced: SystemTime,
    /// A device that was stopped on its way, and where to. It may still report its old state.
    under_way: Option<(String, bool)>,
    place: Whereabouts,
}

impl Director {
    fn run(&mut self) {
        self.watch_net();
        loop {
            let cmd = match self.queue.pop_front() {
                Some(cmd) => Ok(cmd),
                None => self.rx.recv_timeout(Duration::from_secs(1)),
            };
            self.stop = false;
            rest::needed(cmd.is_ok() || self.film_needs_us());
            match cmd {
                Ok(Cmd::All(on)) => self.all(on),
                Ok(Cmd::One(host)) => self.one(&host),
                Ok(Cmd::Relink) => self.relink(true),
                Ok(Cmd::Cancel) => {}
                // What the box has said last is old by now.
                Err(RecvTimeoutError::Timeout) if rest::rests() => self.lost = None,
                Err(RecvTimeoutError::Timeout) => {
                    self.watch_net();
                    self.watch_film();
                    self.watch_link();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let film = self.film;
            let ending = film == Some(true) && self.ended.is_some();
            let shown = { let s = self.cinema.shared(); (s.film, s.ending) };
            if shown != (film, ending) {
                self.cinema.change(|s| (s.film, s.ending) = (film, ending));
            }
            rest::needed(self.film_needs_us());
        }
    }

    /// A film runs, and something of it is within reach. Whoever leaves the house with the phone takes the app along.
    fn film_needs_us(&self) -> bool {
        self.film == Some(true) && self.away.is_none_or(|t| t.elapsed() < GONE)
    }

    /// Whether the user wants something else in the meantime.
    fn stopped(&mut self) -> bool {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::Cancel => {
                    self.stop = true;
                    self.queue.retain(|c| !matches!(c, Cmd::All(_)));
                }
                cmd => {
                    self.stop |= matches!(cmd, Cmd::All(_));
                    self.queue.push_back(cmd);
                }
            }
        }
        self.stop
    }

    /// Waits until `done`, up to the limit. False when the user has stopped it or the time is over.
    fn wait(&mut self, limit: Duration, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let end = Instant::now() + limit;
        loop {
            if done(self) {
                return true;
            }
            if self.stopped() || Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())));
        }
    }

    fn show(&self, d: &Device, state: State) {
        self.cinema.change(|s| s.states.extend([(d.host.clone(), state)]));
    }

    fn note(&self, note: Note) {
        self.cinema.change(|s| s.note = Some(note));
    }

    fn all(&mut self, on: bool) {
        let with_box = self.cinema.shared().home.here;
        let mut steps: Vec<Device> = self.cinema.shared().home.devices.iter().filter(|d| if d.kind == Kind::SyncBox { with_box } else { d.takes_part }).cloned().collect();
        if !on {
            steps.reverse();
            steps.sort_by_key(|d| d.role != Role::SyncBox); // sync ends at once, whatever the order
        }
        self.cinema.change(|s| {
            s.running = Some(on);
            s.note = None;
            s.states.extend(steps.iter().map(|d| (d.host.clone(), State::Waiting)));
        });
        if !with_box && on && self.film != Some(true) {
            self.remember(AreaName::default());
        }
        let mut switched = false;
        for (i, d) in steps.iter().enumerate() {
            if self.stopped() {
                break;
            }
            self.show(d, State::Switching);
            let changed = if d.kind == Kind::SyncBox { self.sync(d, on, switched) } else { self.switch(d, on) };
            switched |= changed;
            if changed && i + 1 < steps.len() {
                let state = self.cinema.shared().states.get(&d.host).copied();
                let pause = Duration::from_secs(d.pause.into());
                self.show(d, State::Pause(Instant::now() + pause));
                self.wait(pause, |_| false);
                self.show(d, state.unwrap_or(State::Unclear));
            }
        }
        if !with_box && !self.stop {
            if on { self.film_starts(AreaName::default(), true) } else { self.film_ends(Around::All) }
        }
        self.cinema.change(|s| {
            s.running = None;
            s.states.retain(|_, s| *s != State::Waiting);
        });
        let _ = self.cinema.poke.send(());
    }

    fn one(&mut self, host: &str) {
        let Some(d) = self.cinema.shared().home.devices.iter().find(|d| d.host == host && d.kind != Kind::SyncBox).cloned() else { return };
        self.cinema.change(|s| s.note = None);
        let on = self.power(&d).is_ok_and(|p| p == Power::On);
        self.show(&d, State::Switching);
        self.switch(&d, !on);
        self.stopped();
        self.queue.retain(|c| !matches!(c, Cmd::One(h) if h == host)); // a second click while it was switching
        let _ = self.cinema.poke.send(());
    }

    fn power(&self, d: &Device) -> Result<Power, Error> {
        let own = self.cinema.shared().home.identity.clone();
        let _one_at_a_time = self.wire.lock().unwrap();
        d.power(own.as_ref())
    }

    /// Switches a device and waits until it is ready. Gives whether there was anything to switch.
    fn switch(&mut self, d: &Device, on: bool) -> bool {
        let wanted = Power::from(on);
        if let Some((_, before)) = self.under_way.take_if(|w| w.0 == d.host && w.1 != on) {
            let mut asked = None::<Instant>;
            self.wait(d.patience(before), |me| {
                if asked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                    return false;
                }
                asked = Some(Instant::now());
                me.power(d).is_ok_and(|p| p == Power::from(before))
            });
        }
        let mut now = self.power(d);
        if on && matches!(now, Err(Error::Offline(_))) {
            // Some sleep so deep that they miss the first question.
            self.wait(Duration::from_secs(4), |_| false);
            now = self.power(d);
        }
        match now {
            Ok(p) if p == wanted => {
                self.show(d, p.into());
                return false;
            }
            Ok(_) => {}
            Err(e) => {
                self.show(d, e.clone().into());
                match e {
                    Error::NotPaired | Error::WrongCertificate => self.note(Note::NotPaired(d.name.clone())),
                    _ if on => self.note(Note::Silent(d.name.clone(), d.kind)),
                    _ => {} // it is off so completely that it does not answer
                }
                return false;
            }
        }
        if self.stopped() {
            return false;
        }
        let own = self.cinema.shared().home.identity.clone();
        let sent = {
            let _one_at_a_time = self.wire.lock().unwrap();
            d.switch(own.as_ref(), on)
        };
        let mut last = State::Switching;
        let mut asked = Instant::now();
        let ready = sent.is_ok()
            && self.wait(d.patience(on), |me| {
                if asked.elapsed() < Duration::from_secs(1) {
                    return false;
                }
                let now = me.power(d);
                asked = Instant::now();
                last = now.clone().map_or_else(State::from, State::from);
                match now {
                    Ok(p) => p == wanted || !on && p == Power::Unclear,
                    Err(e) => !on && matches!(e, Error::Offline(_)),
                }
            });
        self.under_way = (!ready && self.stop).then(|| (d.host.clone(), on));
        self.show(d, if last == State::Switching { State::Unclear } else { last });
        if !ready && !self.stop {
            self.note(Note::Slow(d.name.clone()));
        }
        true
    }

    /// The state of the Sync Box, if it answers.
    fn status(&self) -> Option<Status> {
        let s = self.sync_box.shared();
        s.status.clone().filter(|_| s.phase == worker::Phase::Ready && !s.old)
    }

    fn sync(&mut self, d: &Device, on: bool, after_others: bool) -> bool {
        self.wait(Duration::from_secs(6), |me| !me.sync_box.shared().old);
        let Some(status) = self.status() else {
            self.show(d, State::Silent);
            if on {
                self.note(Note::Silent("Sync Box".into(), Kind::SyncBox));
            }
            return false; // watch_film finds out whether the film is over
        };
        if status.execution.sync_active == on {
            self.show(d, Power::from(on).into());
            if !on {
                self.film_ends(Around::All);
            }
            return false;
        }
        if on {
            // The lamps may still be coming back from the last film.
            self.wait(Duration::from_secs(20), |me| !me.cinema.shared().bridges.iter().any(|b| b.shared().restoring));
            if self.film != Some(true) || self.cinema.shared().alone {
                self.remember(status.area_name()); // else the lamps still show the last film
            }
            if status.execution.mode == "powersave" {
                // Waking, choosing and starting in one step leaves some boxes without a picture.
                self.sync_box.send(worker::Cmd::Set(json!({"hdmiActive": true})));
                self.wait(Duration::from_secs(10), |me| me.status().is_some_and(|s| s.execution.mode != "powersave"));
            }
            if after_others {
                self.wait(Duration::from_secs(30), |me| me.status().is_some_and(|s| s.signal().is_some() || s.execution.sync_active));
            }
            if self.stopped() {
                self.show(d, State::Off);
                return true;
            }
        }
        self.sync_box.send(worker::Cmd::Set(json!({"syncActive": on})));
        let end = Instant::now() + Duration::from_secs(8);
        let reached = loop {
            match self.status() {
                Some(s) if s.execution.sync_active == on => break true,
                _ if Instant::now() > end => break false,
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        if on && reached {
            self.film_starts(status.area_name(), false);
        } else if on {
            self.note(Note::NoSync);
        } else if reached {
            self.film_ends(Around::All);
        }
        self.show(d, Power::from(on == reached).into());
        true
    }

    /// Lets every Bridge remember its lamps, before the box changes them.
    fn remember(&self, area: AreaName) {
        let (done, answers) = channel();
        let bridges = self.cinema.shared().bridges.clone();
        bridges.iter().for_each(|b| b.send(bridge::Cmd::Remember(area.clone(), done.clone())));
        let end = Instant::now() + Duration::from_secs(3);
        for _ in &bridges {
            let _ = answers.recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }

    /// `alone`: without the Sync Box.
    fn film_starts(&mut self, area: AreaName, alone: bool) {
        self.film = Some(true);
        self.leads = None;
        self.cinema.shared().alone = alone;
        self.ended = None;
        self.synced = SystemTime::now();
        let dim = self.cinema.shared().home.dim.clone();
        let music = !alone && self.status().is_some_and(|s| s.sync_mode() == "music");
        if !music {
            // The WiZ lamps have a choice of their own.
            let bridges = self.cinema.shared().bridges.iter().filter(|b| dim.on || b.id == wiz::ID).cloned().collect::<Vec<_>>();
            bridges.iter().for_each(|b| b.send(bridge::Cmd::Dim { area: area.clone(), rooms: dim.rooms.clone(), level: dim.level }));
        }
    }

    fn film_ends(&mut self, around: Around) {
        self.film = Some(false);
        self.cinema.shared().alone = false;
        self.ended = None;
        self.cinema.lamps(|| bridge::Cmd::Restore(around));
    }

    /// The film has ended without the app. After a longer time the lamps around the television stay as somebody may have set them since.
    fn film_has_ended(&mut self) {
        let lately = self.synced.elapsed().is_ok_and(|t| t < RECENT);
        // Perhaps somebody has gone to bed and has switched everything off with another device.
        let dark = {
            let s = self.cinema.shared();
            let hue = || s.bridges.iter().filter(|b| b.id != wiz::ID);
            hue().any(|b| b.shared().went_dark()) && !hue().any(|b| b.shared().lights.values().any(|l| l.on && l.is_lamp()))
        };
        self.film_ends(if lately && !dark { Around::Lit } else { Around::Leave });
    }

    /// Sync may also be started and ended by the box itself, the remote control or another app.
    /// Whether the film has been over for so long.
    fn over(&mut self, limit: Duration) -> bool {
        if self.ended.is_none() {
            self.cinema.lamps(|| bridge::Cmd::Look);
        }
        self.ended.get_or_insert_with(Instant::now).elapsed() > limit
    }

    /// The television tells how long a film without the Sync Box goes on.
    fn watch_television(&mut self) {
        let (leads, state, asked, tv_off) = {
            let s = self.cinema.shared();
            let leads = leader(&s.home.devices, &s.states, self.leads.as_deref());
            let tv_off = leads.is_some_and(|d| d.role != Role::Tv) && s.home.devices.iter().any(|d| d.takes_part && d.role == Role::Tv && s.states.get(&d.host) == Some(&State::Off));
            let leads = leads.map(|d| d.host.clone());
            let state = leads.as_ref().and_then(|h| s.states.get(h).copied());
            (leads, state, s.asked, tv_off)
        };
        if state == Some(State::On) {
            self.leads = leads;
        }
        match (self.film, state) {
            (Some(true), Some(State::On)) => {
                self.synced = asked.unwrap_or(self.synced);
                self.ended = None;
            }
            (Some(true), Some(State::Off) | None) => {
                if self.over(PATIENCE) {
                    self.film_has_ended();
                }
            }
            (Some(true), _) => {
                if self.over(GONE) {
                    self.film_has_ended();
                }
            }
            // The app was closed in between. A television that is on may still show the film.
            (None, Some(State::On)) if !tv_off && self.cinema.shared().bridges.iter().any(|b| b.shared().remembers()) => {
                self.film = Some(true);
                self.cinema.shared().alone = true;
            }
            // Without an answer the film may still go on, also with a Sync Box that is only silent for a while.
            (None, _) if asked.is_some() && (tv_off || state == Some(State::Off) || self.over(GONE)) => {
                self.film = Some(false);
                self.ended = None;
                self.cinema.lamps(|| bridge::Cmd::Restore(Around::Leave));
            }
            _ => {}
        }
    }

    fn watch_film(&mut self) {
        let alone = {
            let s = self.cinema.shared();
            s.alone || !s.home.here
        };
        if alone && !self.status().is_some_and(|s| s.execution.sync_active) {
            self.away = None;
            return self.watch_television();
        }
        if std::mem::take(&mut self.cinema.shared().alone) {
            self.film = Some(false); // until now it was one without the box, so nothing is remembered of its lamps
        }
        let Some(status) = self.status() else {
            // The box has no power or no network. Without any Bridge it is rather this computer that has none.
            let someone = self.cinema.shared().bridges.iter().any(|b| b.shared().phase == bridge::Phase::Ready);
            self.away = if someone { None } else { self.away.or(Some(Instant::now())) };
            if self.film == Some(true) && someone {
                if self.over(GONE) {
                    self.film_has_ended();
                }
            } else {
                self.ended = None;
            }
            return;
        };
        self.away = None;
        if status.execution.sync_active {
            self.synced = self.sync_box.shared().read.unwrap_or(self.synced);
        }
        match (self.film, status.execution.sync_active) {
            (None, true) => self.film = Some(true), // it was running before the app: nothing is changed now
            (None, false) => {
                // The film has ended while the app was closed.
                self.film = Some(false);
                self.cinema.lamps(|| bridge::Cmd::Restore(Around::Leave));
            }
            (Some(false), true) => {
                self.remember(status.area_name());
                self.film_starts(status.area_name(), false);
            }
            (Some(true), false) => {
                if self.over(PATIENCE) {
                    self.film_has_ended();
                }
            }
            _ => self.ended = None,
        }
    }

    /// Notices when this device is in another network than the paired ones, for example a phone in the Wi-Fi for guests, and connects anew when
    /// it has moved.
    fn watch_net(&mut self) {
        let (box_host, box_phase) = {
            let b = self.sync_box.shared();
            (b.host.clone(), b.phase.clone())
        };
        let boxed = box_host.is_some();
        let (hosts, answered, announced, before) = {
            let s = self.cinema.shared();
            let hosts: Vec<String> = s.home.bridges.iter().map(|b| b.host.clone()).chain(s.home.devices.iter().filter(|d| d.kind != Kind::SyncBox).map(|d| d.host.clone())).chain(s.home.wiz.iter().map(|l| l.host.clone())).chain(box_host).collect();
            let answered = box_phase.is_answer() || s.bridges.iter().any(|b| b.shared().phase.is_answer()) || s.states.values().any(|s| matches!(s, State::On | State::Off | State::Unclear));
            let announced = s.there.iter().any(|t| t.kind == "_huesync._tcp" && boxed || names(&s.home, t));
            (hosts, answered, announced, (s.net, s.far))
        };
        let addresses = hosts.iter().filter_map(|h| h.split(':').next()?.parse().ok());
        // An unusual refusal says nothing about the network.
        let ways: BTreeMap<_, _> = addresses.map(|to| Ok((to, net::own_address(to)?))).collect::<std::io::Result<_>>().unwrap_or_default();
        let now = Instant::now();
        let moved = self.place.go(&ways, now);
        if let Some(moved) = moved {
            self.connect_anew(moved);
        }
        let net = self.place.hear(answered && moved.is_none(), announced && moved.is_none(), now);
        let net = if box_phase == worker::Phase::Updating { Net::Home } else { net };
        let now = (net, self.place.far());
        if before != now {
            self.cinema.change(|s| (s.net, s.far) = now);
        }
    }

    /// The connections from before only keep everybody waiting, and what was known by them is old.
    fn connect_anew(&self, moved: Moved) {
        if moved == Moved::Theirs {
            // Nothing is old here, and a first answer may already be on its way.
            self.sync_box.send(worker::Cmd::AtOnce);
            return self.cinema.lamps(|| bridge::Cmd::AtOnce);
        }
        let away = self.place.net == Net::Elsewhere;
        self.sync_box.send(worker::Cmd::Anew(away));
        self.cinema.lamps(|| bridge::Cmd::Anew(away));
        self.cinema.change(|s| {
            s.moves += 1;
            s.there.clear();
            if s.alone {
                s.states.values_mut().for_each(|s| *s = State::Silent); // the film goes on, although the app does not see it now
            } else {
                s.states.clear();
            }
            if moved == Moved::Elsewhere {
                s.open.iter_mut().filter(|o| o.waits()).for_each(Open::stop);
                s.open.retain(|o| o.lost || o.state == Need::Done); // the others are in the network from before
            }
        });
        let _ = self.cinema.poke.send(());
        let _ = self.cinema.look.send(());
    }

    /// The box has lost its Bridge and does not find back by itself.
    fn watch_link(&mut self) {
        let Some(status) = self.status() else { return };
        if status.bridge_ok() {
            self.lost = None;
            self.area = status.hue.group_id;
            return;
        }
        // Not lost: on its way, taken by another app, never linked, or meant to work alone. And as long as there is a picture only the area
        // can be chosen again, so the time counts from its end.
        let state = status.hue.connection_state.as_str();
        let watching = state != "invalidgroup" && (status.signal().is_some() || status.execution.sync_active);
        if watching || ["", "connecting", "busy", "uninitialized"].contains(&state) || status.hue.operating_mode == "standalone" {
            self.lost = None;
            return;
        }
        let (since, done) = *self.lost.get_or_insert((Instant::now(), false));
        if !done && since.elapsed() > LOST {
            self.lost = Some((since, true));
            self.relink(false);
        }
    }

    fn relink(&mut self, asked: bool) {
        let Some(status) = self.status() else { return };
        let groups = &status.hue.groups;
        if status.hue.connection_state == "invalidgroup" {
            // Only an area that has worked before, or the only one there is.
            let area = groups.keys().find(|k| **k == self.area).or(groups.keys().next().filter(|_| groups.len() == 1));
            if let Some(area) = area {
                self.sync_box.send(worker::Cmd::Set(json!({"hueTarget": area})));
            }
            return;
        }
        // Starting anew interrupts the picture, so without being asked only when there is none, and not again and again.
        let seldom = self.restarted.is_none_or(|t| t.elapsed() > Duration::from_secs(3600));
        if asked || status.signal().is_none() && !status.execution.sync_active && status.device.action == "none" && seldom {
            self.restarted = Some(Instant::now());
            self.sync_box.send(worker::Cmd::Restart);
        }
    }
}

#[cfg(test)]
#[path = "cinema_test.rs"]
mod tests;

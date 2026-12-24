//! Background thread: all network traffic happens here, the window only reads `Shared`.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use crate::api::{Client, Error, Status};
use crate::cinema::Note;
use crate::config::{self, Config};
use crate::net::{self, services};
use crate::rest;

pub enum Cmd {
    /// Change something under `/execution`.
    Set(Value),
    /// Start the box anew, which also makes it look for its Bridge again.
    Restart,
    CheckUpdate,
    StartUpdate,
    AutoUpdate(bool),
    /// The app was paired with a box, and that is kept already. An older pairing is not needed any more.
    Paired(Config),
    /// This device has another address now, so the connection from before is dead. `true`: the box has perhaps another one too, so it is
    /// looked for at once.
    Anew(bool),
    /// Only the last: it is looked for at once when it does not answer.
    AtOnce,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Phase {
    #[default]
    Connecting,
    NotPaired,
    /// It was paired, and the box does not know the app any more.
    Forgotten,
    Ready,
    Updating,
    Failed(Error),
}

impl Phase {
    /// The box itself has said something. Another certificate comes from somebody else.
    pub fn is_answer(&self) -> bool {
        matches!(self, Phase::Ready | Phase::Forgotten | Phase::Failed(Error::Busy | Error::Refused(_)))
    }
}

#[derive(Default)]
pub struct Shared {
    pub phase: Phase,
    pub status: Option<Status>,
    /// When the box said so, by the clock on the wall: the computer may have slept since.
    pub read: Option<SystemTime>,
    /// The app rests or has rested, and the status is from before that.
    pub old: bool,
    /// The last command was refused.
    pub refused: bool,
    /// A search for new firmware has finished since the start.
    pub update_checked: bool,
    /// The address of the box that is paired.
    pub host: Option<String>,
    /// It is silent and was not found at another address either.
    pub gone: bool,
    /// The pairing could not be read or kept. The window takes it over.
    pub note: Option<Note>,
    /// How often this device has got another address. What was asked before that counts no more.
    moves: u32,
}

#[derive(Clone)]
pub struct Handle {
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        match cmd {
            Cmd::Paired(_) => self.shared().phase = Phase::Connecting,
            Cmd::Anew(_) => {
                let mut s = self.shared();
                s.moves += 1;
                if !matches!(s.phase, Phase::NotPaired | Phase::Updating) {
                    s.phase = Phase::Connecting;
                }
            }
            _ => {}
        }
        let _ = self.tx.send(cmd);
    }

    pub fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }
}

pub fn start(repaint: impl Fn() + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let worker = Worker { rx, shared: shared.clone(), repaint: Box::new(repaint), config: None, client: None, updating: None, silent_since: None, at_once: false };
    std::thread::spawn(move || worker.run());
    Handle { tx, shared }
}

/// Shows `status` and talks to nobody.
#[cfg(debug_assertions)]
pub fn demo(status: Status) -> Handle {
    Handle { tx: channel().0, shared: Arc::new(Mutex::new(Shared { phase: Phase::Ready, status: Some(status), ..Default::default() })) }
}

const POLL: Duration = Duration::from_secs(2);
/// How long the box has to be silent before it is looked for at other addresses.
const ELSEWHERE: Duration = Duration::from_secs(20);
const UPDATE_LIMIT: Duration = Duration::from_secs(15 * 60);

struct Worker {
    rx: Receiver<Cmd>,
    shared: Arc<Mutex<Shared>>,
    repaint: Box<dyn Fn() + Send>,
    /// The pairing in use, and the way to the box with it.
    config: Option<Config>,
    client: Option<Arc<Client>>,
    /// Firmware version before a running update, and when it started.
    updating: Option<(String, Instant)>,
    /// Since when the box does not answer, or since the last look for it elsewhere.
    silent_since: Option<Instant>,
    /// It is looked for elsewhere as soon as it does not answer.
    at_once: bool,
}

impl Worker {
    fn change(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.shared.lock().unwrap());
        (self.repaint)();
    }

    fn phase(&self, phase: Phase) {
        self.change(|s| s.phase = phase);
    }

    fn run(mut self) {
        match config::load_or_damaged() {
            Ok(Some(c)) => self.take(c),
            Ok(None) => self.phase(Phase::NotPaired),
            Err(()) => self.change(|s| (s.phase, s.note) = (Phase::NotPaired, Some(Note::Damaged))),
        }
        loop {
            let rests = rest::rests() && self.updating.is_none();
            if !rests {
                self.poll();
            }
            if self.shared.lock().unwrap().old != rests {
                self.change(|s| s.old = rests);
            }
            match self.rx.recv_timeout(if rests { POLL / 4 } else { POLL }) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn take(&mut self, c: Config) {
        self.client = Some(Arc::new(Client::new(&c.host, Some(c.token.clone()), c.cert_sha256.clone())));
        self.change(|s| (s.host, s.gone) = (Some(c.host.clone()), false));
        self.config = Some(c);
        self.silent_since = None;
    }

    fn keep(&self, c: &Config) {
        if let Err(e) = config::save(c) {
            eprintln!("cannot save the configuration: {e}");
            self.change(|s| s.note = Some(Note::CannotSave));
        }
    }

    /// Another window of the app may have paired in the meantime. Gives whether there is something new to try.
    fn read_again(&mut self) -> bool {
        let new = config::load().filter(|c| self.config.as_ref().is_none_or(|old| old.token != c.token || old.host != c.host));
        new.map(|c| self.take(c)).is_some()
    }

    /// The router may have given the box another address. The pinned certificate proves that it is the same one, before the token is sent.
    fn look_elsewhere(&mut self) -> bool {
        let Some(old) = self.config.clone().filter(|c| c.cert_sha256.is_some() && config::has_box()) else { return false };
        // Nobody waits for this search: without a network it ends, and the known address is asked again.
        for s in services(&["_huesync._tcp"], Duration::from_secs(3), Duration::ZERO, false) {
            let c = Config { host: s.ip.to_string(), ..old.clone() };
            if c.host != old.host && Client::new(&c.host, Some(c.token.clone()), c.cert_sha256.clone()).status().is_ok() {
                if self.read_again() {
                    return true; // another window was faster, and its pairing is not written over
                }
                self.keep(&c);
                self.take(c);
                return true;
            }
        }
        false
    }

    fn poll(&mut self) {
        let Some(client) = self.client.clone() else {
            if config::has_box() && self.read_again() {
                self.phase(Phase::Connecting);
            }
            return;
        };
        let moves = self.shared.lock().unwrap().moves;
        let Some(result) = net::unless(|| self.shared.lock().unwrap().moves != moves, move || client.status()) else {
            return; // that was in another network
        };
        if let Some((old, since)) = &self.updating {
            let done = matches!(&result, Ok(s) if s.device.firmware_version != *old && s.device.action == "none");
            if !done && since.elapsed() < UPDATE_LIMIT {
                return; // the box restarts in between, so silence is expected
            }
            self.updating = None;
        }
        let patience = if self.at_once { Duration::ZERO } else { ELSEWHERE };
        let other_way = match &result {
            Err(Error::NotPaired | Error::Offline(_) | Error::WrongCertificate) if self.read_again() => true,
            Err(Error::Offline(_) | Error::WrongCertificate) if self.silent_since.get_or_insert_with(Instant::now).elapsed() >= patience => {
                (self.silent_since, self.at_once) = (None, false);
                let found = self.look_elsewhere();
                self.change(|s| s.gone = !found);
                found
            }
            Err(Error::Offline(_) | Error::WrongCertificate) => false,
            _ => {
                (self.silent_since, self.at_once) = (None, false);
                false
            }
        };
        if other_way {
            return self.phase(Phase::Connecting);
        }
        self.change(|s| match result {
            Ok(status) => {
                (s.phase, s.gone) = (Phase::Ready, false);
                s.status = Some(status);
                s.read = Some(SystemTime::now());
            }
            Err(Error::NotPaired) => s.phase = Phase::Forgotten,
            Err(e) => s.phase = Phase::Failed(e),
        });
    }

    fn handle(&mut self, cmd: Cmd) {
        let result = match (cmd, &self.client) {
            (Cmd::Paired(config), _) => {
                self.take(config);
                return self.phase(Phase::Connecting);
            }
            (_, None) => return,
            (Cmd::AtOnce, _) => return self.at_once = true,
            (Cmd::Anew(away), _) => {
                if let Some(c) = &self.config {
                    self.client = Some(Arc::new(Client::new(&c.host, Some(c.token.clone()), c.cert_sha256.clone())));
                }
                (self.silent_since, self.at_once) = (None, away);
                return self.change(|s| {
                    s.gone = false;
                    if s.phase != Phase::Updating {
                        s.phase = Phase::Connecting;
                    }
                });
            }
            (Cmd::Set(body), Some(c)) => c.put("/execution", &body),
            (Cmd::Restart, Some(c)) => c.put("/device", &json!({"action": "doSoftwareRestart"})),
            (Cmd::AutoUpdate(on), Some(c)) => c.put("/device", &json!({"update": {"autoUpdateEnabled": on}})),
            (Cmd::CheckUpdate, Some(c)) => {
                let r = c.put("/device", &json!({"action": "checkForFirmwareUpdates"}));
                let end = Instant::now() + Duration::from_secs(20);
                while r.is_ok() && Instant::now() < end {
                    std::thread::sleep(Duration::from_secs(1));
                    if c.status().is_ok_and(|s| s.device.action == "none") {
                        break;
                    }
                }
                self.change(|s| s.update_checked = r.is_ok());
                r
            }
            (Cmd::StartUpdate, Some(c)) => {
                let r = c.put("/device", &json!({"action": "doFirmwareUpdate"}));
                if r.is_ok() {
                    let old = self.shared.lock().unwrap().status.as_ref().map(|s| s.device.firmware_version.clone());
                    self.updating = Some((old.unwrap_or_default(), Instant::now()));
                    self.change(|s| {
                        s.phase = Phase::Updating;
                        s.update_checked = false;
                    });
                }
                r
            }
        };
        self.change(|s| s.refused = result.is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not together with the other tests, because it takes the config folder of this process.
    #[test]
    #[ignore = "needs tools/mock_box.py: CONTROL_8K_MOCK=127.0.0.1:PORT XDG_CONFIG_HOME=EMPTY_FOLDER cargo test signs_off -- --ignored"]
    fn pairs_with_a_made_up_box_and_signs_off() {
        let Ok(host) = std::env::var("CONTROL_8K_MOCK") else { return };
        let (_tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut worker = Worker { rx, shared, repaint: Box::new(|| ()), config: None, client: None, updating: None, silent_since: None, at_once: false };
        let client = Client::new(&host, None, None);
        let made = (0..50).find_map(|_| client.register().unwrap().or_else(|| { std::thread::sleep(Duration::from_millis(200)); None })).expect("the button was pressed");
        let new = Config { host: host.clone(), token: made.token, cert_sha256: client.certificate(), registration: made.id };
        config::save(&new).unwrap();
        worker.handle(Cmd::Paired(new));
        let c = config::load().expect("paired");
        assert_eq!((c.host, c.token.as_str(), c.registration.as_deref()), (host, "tok42", Some("42")));
        assert!(c.cert_sha256.is_some_and(|c| c.len() == 64));
        assert!(!config::forget().unwrap(), "the box has taken the app off its list");
        assert!(config::load().is_none());
    }
}

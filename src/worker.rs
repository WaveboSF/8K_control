//! Background thread: all network traffic happens here, the window only reads `Shared`.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{Client, Error, Status, discover, patiently};
use crate::config::{self, Config};

pub enum Cmd {
    /// Change something under `/execution`.
    Set(Value),
    CheckUpdate,
    StartUpdate,
    AutoUpdate(bool),
    /// Pair with the box at this address; empty means search for it.
    Pair(String),
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Phase {
    #[default]
    Connecting,
    NotPaired,
    Searching,
    NotFound,
    /// Waiting for the button on the front of the box.
    PressButton,
    Ready,
    Updating,
    Failed(Error),
}

#[derive(Default)]
pub struct Shared {
    pub phase: Phase,
    pub status: Option<Status>,
    /// The last command was refused.
    pub refused: bool,
    /// A search for new firmware has finished since the start.
    pub update_checked: bool,
}

pub struct Handle {
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }
}

pub fn start(repaint: impl Fn() + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let worker = Worker { rx, shared: shared.clone(), repaint: Box::new(repaint), client: None, asking: false, updating: None };
    std::thread::spawn(move || worker.run());
    Handle { tx, shared }
}

/// Shows `status` and talks to nobody.
#[cfg(debug_assertions)]
pub fn demo(status: Status) -> Handle {
    Handle { tx: channel().0, shared: Arc::new(Mutex::new(Shared { phase: Phase::Ready, status: Some(status), ..Default::default() })) }
}

const POLL: Duration = Duration::from_secs(2);
const UPDATE_LIMIT: Duration = Duration::from_secs(15 * 60);

struct Worker {
    rx: Receiver<Cmd>,
    shared: Arc<Mutex<Shared>>,
    repaint: Box<dyn Fn() + Send>,
    client: Option<Client>,
    /// A new pairing has not succeeded. Its result stays in the window until the older pairing works again.
    asking: bool,
    /// Firmware version before a running update, and when it started.
    updating: Option<(String, Instant)>,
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
        match config::load() {
            Some(c) => self.client = Some(Client::new(&c.host, Some(c.token), c.cert_sha256)),
            None => self.phase(Phase::NotPaired),
        }
        loop {
            self.poll();
            match self.rx.recv_timeout(POLL) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn poll(&mut self) {
        let Some(client) = &self.client else { return };
        let result = client.status();
        if let Some((old, since)) = &self.updating {
            let done = matches!(&result, Ok(s) if s.device.firmware_version != *old && s.device.action == "none");
            if !done && since.elapsed() < UPDATE_LIMIT {
                return; // the box restarts in between, so silence is expected
            }
            self.updating = None;
        }
        self.asking &= result.is_err();
        let asking = self.asking;
        self.change(|s| match result {
            Ok(status) => {
                s.phase = Phase::Ready;
                s.status = Some(status);
            }
            Err(_) if asking => {}
            Err(Error::NotPaired) => s.phase = Phase::NotPaired,
            Err(e) => s.phase = Phase::Failed(e),
        });
    }

    fn handle(&mut self, cmd: Cmd) {
        let result = match (cmd, &self.client) {
            (Cmd::Pair(host), _) => return self.pair(host),
            (Cmd::Cancel, _) | (_, None) => return,
            (Cmd::Set(body), Some(c)) => c.put("/execution", &body),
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

    /// An older pairing stays in use until the new one is complete.
    fn pair(&mut self, host: String) {
        self.asking = true;
        self.phase(Phase::Searching);
        let host = if host.is_empty() {
            match discover() {
                Some(h) => h,
                None => return self.phase(Phase::NotFound),
            }
        } else {
            host
        };
        let client = Client::new(&host, None, None);
        if !patiently(|| client.device()).is_ok_and(|d| d.device_type.starts_with("HSB")) {
            return self.phase(Phase::NotFound);
        }
        self.phase(Phase::PressButton);
        let end = Instant::now() + Duration::from_secs(120);
        while Instant::now() < end {
            match client.register() {
                Ok(Some(r)) => {
                    let config = Config { host, token: r.token, cert_sha256: client.certificate(), registration: r.id };
                    if let Err(e) = config::save(&config) {
                        eprintln!("cannot save the configuration: {e}");
                    }
                    self.client = Some(Client::new(&config.host, Some(config.token), config.cert_sha256));
                    self.asking = false;
                    return self.phase(Phase::Connecting);
                }
                Ok(None) => {}
                Err(e) => return self.phase(Phase::Failed(e)),
            }
            match self.rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Cmd::Cancel) => break,
                Err(RecvTimeoutError::Disconnected) => return,
                _ => {}
            }
        }
        self.phase(Phase::NotPaired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_new_pairing_keeps_the_old_one() {
        let (_tx, rx) = channel();
        let nobody = "127.0.0.1:9";
        let client = Some(Client::new(nobody, Some("token".into()), None));
        let mut worker = Worker { rx, shared: Default::default(), repaint: Box::new(|| ()), client, asking: false, updating: None };
        worker.pair(nobody.into());
        worker.poll();
        assert!(worker.client.is_some(), "it is asked again, so the app goes on when the box is back");
        assert_eq!(worker.shared.lock().unwrap().phase, Phase::NotFound);
    }

    /// Not together with the other tests, because it takes the config folder of this process.
    #[test]
    #[ignore = "needs tools/mock_box.py: CONTROL_8K_MOCK=127.0.0.1:PORT XDG_CONFIG_HOME=EMPTY_FOLDER cargo test signs_off -- --ignored"]
    fn pairs_with_a_made_up_box_and_signs_off() {
        let Ok(host) = std::env::var("CONTROL_8K_MOCK") else { return };
        let (_tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut worker = Worker { rx, shared, repaint: Box::new(|| ()), client: None, asking: false, updating: None };
        worker.pair(host.clone());
        let c = config::load().expect("paired");
        assert_eq!((c.host, c.token.as_str(), c.registration.as_deref()), (host, "tok42", Some("42")));
        assert!(c.cert_sha256.is_some_and(|c| c.len() == 64));
        assert!(!config::forget().unwrap(), "the box has taken the app off its list");
        assert!(config::load().is_none());
    }
}

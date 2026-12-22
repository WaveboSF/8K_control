//! Client for the Sync Box's local HTTPS API (`https://<box>/api/v1`).

use std::collections::BTreeMap;
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring as provider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::platform;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The box did not answer.
    Offline(String),
    /// The token is unknown to the box.
    NotPaired,
    /// Another certificate than the one seen while pairing.
    WrongCertificate,
    /// The box refused the request.
    Refused(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    pub device: Device,
    pub hue: Hue,
    pub execution: Execution,
    pub hdmi: Hdmi,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Device {
    pub name: String,
    pub device_type: String,
    pub unique_id: String,
    pub firmware_version: String,
    pub updatable_firmware_version: Option<String>,
    pub action: String,
    pub wifi_state: String,
    pub update: Update,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Update {
    pub auto_update_enabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hue {
    pub connection_state: String,
    pub group_id: String,
    pub groups: BTreeMap<String, Group>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Group {
    pub name: String,
    pub num_lights: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Execution {
    pub mode: String,
    pub last_sync_mode: String,
    pub sync_active: bool,
    pub hdmi_source: String,
    pub brightness: u32,
    pub video: ModeSettings,
    pub game: ModeSettings,
    pub music: ModeSettings,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModeSettings {
    pub intensity: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hdmi {
    pub input1: Port,
    pub input2: Port,
    pub input3: Port,
    pub input4: Port,
    pub content_specs: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Port {
    pub name: String,
    pub status: String,
}

impl Status {
    /// The sync mode in use, or the one that starts when sync is switched on.
    pub fn sync_mode(&self) -> &str {
        match self.execution.mode.as_str() {
            m @ ("video" | "game" | "music") => m,
            _ => &self.execution.last_sync_mode,
        }
    }

    pub fn intensity(&self) -> &str {
        match self.sync_mode() {
            "game" => &self.execution.game.intensity,
            "music" => &self.execution.music.intensity,
            _ => &self.execution.video.intensity,
        }
    }

    pub fn bridge_ok(&self) -> bool {
        matches!(self.hue.connection_state.as_str(), "connected" | "streaming")
    }

    pub fn area(&self) -> Option<&Group> {
        self.hue.groups.get(&self.hue.group_id)
    }

    /// `3840 x 2160 @ 60 Hz`, or `None` without a picture.
    pub fn signal(&self) -> Option<String> {
        let (size, rest) = self.hdmi.content_specs.split_once(" @ ")?;
        let rate: u32 = rest.split_whitespace().next()?.parse().ok()?;
        (!size.starts_with("0 ")).then(|| format!("{size} @ {} Hz", (rate + 500) / 1000))
    }

    pub fn inputs(&self) -> [(&'static str, &Port); 4] {
        let h = &self.hdmi;
        [("input1", &h.input1), ("input2", &h.input2), ("input3", &h.input3), ("input4", &h.input4)]
    }
}

/// Pins the box's certificate: it is issued by a private root of the maker and names the
/// box by serial number, so the usual host name check cannot work.
#[derive(Debug)]
struct Pin {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    crypto: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = ring::digest::digest(&ring::digest::SHA256, cert);
        let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let ok = self.expected.as_ref().is_none_or(|e| *e == hex);
        *self.seen.lock().unwrap() = Some(hex);
        if ok {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure))
        }
    }

    fn verify_tls12_signature(
        &self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(m, c, d, &self.crypto.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(m, c, d, &self.crypto.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto.signature_verification_algorithms.supported_schemes()
    }
}

pub struct Client {
    agent: ureq::Agent,
    host: String,
    token: Option<String>,
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl Client {
    /// `cert` is the pinned SHA-256 fingerprint; `None` accepts the first one seen.
    pub fn new(host: &str, token: Option<String>, cert: Option<String>) -> Self {
        // rustls deprecates ring for lacking post-quantum key exchange; the box offers none anyway.
        #[allow(deprecated)]
        let crypto = Arc::new(provider::default_provider());
        let seen = Arc::new(Mutex::new(None));
        let pin = Pin { expected: cert.clone(), seen: seen.clone(), crypto: crypto.clone() };
        let tls = rustls::ClientConfig::builder_with_provider(crypto)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pin))
            .with_no_client_auth();
        // The agent keeps the connection open: each new handshake costs the box about 2.5 s.
        let agent = ureq::AgentBuilder::new()
            .tls_config(Arc::new(tls))
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .redirects(0)
            .build();
        Self { agent, host: host.to_owned(), token, expected: cert, seen }
    }

    pub fn certificate(&self) -> Option<String> {
        self.seen.lock().unwrap().clone()
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<String, Error> {
        let mut req = self.agent.request(method, &format!("https://{}/api/v1{path}", self.host));
        if let Some(t) = &self.token {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        let answer = match body {
            Some(b) => req.set("Content-Type", "application/json").send_string(&b.to_string()),
            None => req.call(),
        };
        match answer {
            Ok(r) => r.into_string().map_err(|e| Error::Offline(e.to_string())),
            Err(ureq::Error::Status(401, _)) => Err(Error::NotPaired),
            Err(ureq::Error::Status(_, r)) => Err(Error::Refused(r.into_string().unwrap_or_default())),
            Err(ureq::Error::Transport(t)) => {
                if self.expected.is_some() && self.certificate().is_some_and(|s| Some(s) != self.expected) {
                    Err(Error::WrongCertificate)
                } else {
                    Err(Error::Offline(t.to_string()))
                }
            }
        }
    }

    pub fn status(&self) -> Result<Status, Error> {
        serde_json::from_str(&self.call("GET", "", None)?).map_err(|e| Error::Refused(e.to_string()))
    }

    /// Readable without a token.
    pub fn device(&self) -> Result<Device, Error> {
        serde_json::from_str(&self.call("GET", "/device", None)?).map_err(|e| Error::Refused(e.to_string()))
    }

    pub fn put(&self, path: &str, body: &Value) -> Result<(), Error> {
        self.call("PUT", path, Some(body)).map(drop)
    }

    /// `Ok(None)` until the button on the front of the box has been held.
    pub fn register(&self) -> Result<Option<Registration>, Error> {
        let body = json!({"appName": "8K_control", "instanceName": "PC"});
        match self.call("POST", "/registrations", Some(&body)) {
            Ok(text) => Ok(registration(&text)),
            Err(Error::Refused(text)) if serde_json::from_str::<Value>(&text).is_ok_and(|v| v["code"] == 16) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Takes the app off the list of the box. The box allows this only for the registration of the token in use.
    pub fn unregister(&self, id: &str) -> Result<(), Error> {
        self.call("DELETE", &format!("/registrations/{id}"), None).map(drop)
    }
}

/// What the box gives out when it is paired.
#[derive(Debug, PartialEq)]
pub struct Registration {
    /// Needed only to sign off again.
    pub id: Option<String>,
    pub token: String,
}

fn registration(answer: &str) -> Option<Registration> {
    let v: Value = serde_json::from_str(answer).ok()?;
    let id = match &v["registrationId"] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    // It becomes part of an address.
    let id = id.filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    Some(Registration { id, token: v["accessToken"].as_str()?.to_owned() })
}

fn mdns_query() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in ["_huesync", "_tcp", "local"] {
        q.push(part.len() as u8);
        q.extend_from_slice(part.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 12, 0, 1]); // PTR, IN
    q
}

/// Repeats a request while the box is silent, as long as the system may still be asking the user whether the app may use the network.
pub fn patiently<T>(request: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    let end = Instant::now() + platform::PERMISSION;
    loop {
        match request() {
            Err(Error::Offline(_)) if Instant::now() < end => std::thread::sleep(Duration::from_secs(1)),
            other => return other,
        }
    }
}

/// Looks for a Sync Box on the local network for up to four seconds, or longer while the system refuses to send.
pub fn discover() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let start = Instant::now();
    let mut limit = Duration::from_secs(4);
    let mut buf = [0; 2048];
    while start.elapsed() < limit {
        if socket.send_to(&mdns_query(), "224.0.0.251:5353").is_err() {
            limit = limit.max(platform::PERMISSION);
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if let Ok((n, from)) = socket.recv_from(&mut buf)
            && buf[..n].windows(8).any(|w| w == b"_huesync")
        {
            return Some(from.ip().to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_keeps_the_number_for_signing_off() {
        let of = |id: Option<&str>| Some(Registration { id: id.map(str::to_owned), token: "t".into() });
        assert_eq!(registration(r#"{"registrationId":"7","accessToken":"t"}"#), of(Some("7")));
        assert_eq!(registration(r#"{"registrationId":7,"accessToken":"t"}"#), of(Some("7")));
        assert_eq!(registration(r#"{"registrationId":"../device","accessToken":"t"}"#), of(None));
        assert_eq!(registration(r#"{"accessToken":"t"}"#), of(None));
        assert_eq!(registration(r#"{"code":16}"#), None);
    }

    const SAMPLE: &str = r#"{"device":{"name":"Box","deviceType":"HSB2","firmwareVersion":"3.6.0","updatableFirmwareVersion":null},
      "hue":{"connectionState":"streaming","groupId":"a","groups":{"a":{"name":"TV","numLights":8}}},
      "execution":{"mode":"passthrough","lastSyncMode":"game","syncActive":false,"hdmiSource":"input4","brightness":150,
        "video":{"intensity":"subtle"},"game":{"intensity":"high"},"music":{"intensity":"intense"}},
      "hdmi":{"input4":{"name":"Player","status":"linked"},"contentSpecs":"3840 x 2160 @ 59940 - SDR"},"unknown":1}"#;

    #[test]
    fn reads_status_and_falls_back_to_last_mode() {
        let mut s: Status = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!((s.sync_mode(), s.intensity()), ("game", "high"));
        assert!(s.bridge_ok());
        assert_eq!(s.area().unwrap().num_lights, 8);
        assert_eq!(s.signal().as_deref(), Some("3840 x 2160 @ 60 Hz"));
        s.execution.mode = "music".into();
        assert_eq!(s.intensity(), "intense");
    }

    #[test]
    fn no_picture_and_missing_fields() {
        let s: Status = serde_json::from_str(r#"{"hdmi":{"contentSpecs":"0 x 0 @ 0 - SDR"}}"#).unwrap();
        assert_eq!(s.signal(), None);
        assert!(!s.bridge_ok());
        assert_eq!(Status::default().signal(), None);
    }

    /// Writes the brightness that is already set, so nothing changes in the room.
    #[test]
    #[ignore = "needs the paired Sync Box: cargo test -- --ignored"]
    fn real_box_accepts_a_change() {
        let c = crate::config::load().expect("paired");
        let client = Client::new(&c.host, Some(c.token), c.cert_sha256);
        let before = client.status().unwrap().execution.brightness;
        client.put("/execution", &json!({"brightness": before})).unwrap();
        assert_eq!(client.status().unwrap().execution.brightness, before);
        assert!(matches!(client.put("/execution", &json!({"mode": "nonsense"})), Err(Error::Refused(_))));
    }

    #[test]
    fn mdns_question_is_well_formed() {
        let q = mdns_query();
        assert_eq!(q[12], 8);
        assert_eq!(&q[13..21], b"_huesync");
        assert_eq!(&q[q.len() - 5..], &[0, 0, 12, 0, 1]);
    }
}

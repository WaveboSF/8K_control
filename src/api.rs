//! Client for the Sync Box's local HTTPS API (`https://<box>/api/v1`).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

pub use crate::net::{Error, patiently};
use crate::bridge::AreaName;
use crate::net::Https;

/// How box and Bridge list this app, next to its name.
pub const HERE: &str = if cfg!(target_os = "android") { "Phone" } else { "PC" };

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
    /// `standalone` when the box works without a Bridge.
    pub operating_mode: String,
    /// The number of the Bridge that the box uses.
    pub bridge_unique_id: String,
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
    pub fn area_name(&self) -> AreaName {
        AreaName { bridge: self.hue.bridge_unique_id.clone(), id: self.hue.group_id.clone(), name: self.area().map(|a| a.name.clone()).unwrap_or_default() }
    }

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

pub struct Client {
    https: Https,
    token: Option<String>,
}

impl Client {
    /// `cert` is the pinned SHA-256 fingerprint; `None` accepts the first one seen.
    pub fn new(host: &str, token: Option<String>, cert: Option<String>) -> Self {
        Self { https: Https::new(host, cert), token: token.map(|t| format!("Bearer {t}")) }
    }

    pub fn certificate(&self) -> Option<String> {
        self.https.certificate()
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<String, Error> {
        self.https.call(method, &format!("/api/v1{path}"), self.token.as_deref().map(|t| ("Authorization", t)), body)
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
        let body = json!({"appName": "8K_control", "instanceName": HERE});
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
    #[ignore = "needs the paired Sync Box: XDG_CONFIG_HOME=~/.config cargo test real_box -- --ignored"]
    fn real_box_accepts_a_change() {
        let c = crate::config::load().expect("paired");
        let client = Client::new(&c.host, Some(c.token), c.cert_sha256);
        let before = client.status().unwrap().execution.brightness;
        client.put("/execution", &json!({"brightness": before})).unwrap();
        assert_eq!(client.status().unwrap().execution.brightness, before);
        assert!(matches!(client.put("/execution", &json!({"mode": "nonsense"})), Err(Error::Refused(_))));
    }
}

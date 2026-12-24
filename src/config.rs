//! Address, access token and pinned certificate, kept in the user's config folder.
//!
//! What is paired is kept twice, in `NAME.json` and `NAME-copy.json`: if the first one is damaged, the second one takes its place.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::androidtv::Identity;
use crate::api::{Client, Error, patiently};
use crate::bridge;
use crate::devices::{Device, Kind, Role};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    pub host: String,
    pub token: String,
    pub cert_sha256: Option<String>,
    /// The number of this registration in the box. Missing for pairings before 0.3.0 of 22 December 2026.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration: Option<String>,
}

const FOLDER: &str = "control_8k";
/// Begin of the names of the files with what the lamps showed before the film, one for each Bridge.
pub const LAMPS: &str = "lamps-";

/// A file in the app's config folder.
pub fn file(name: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if std::env::var_os("XDG_CONFIG_HOME").is_none() {
        // A test never touches the settings of whoever starts it, unless their folder is named.
        return Some(std::env::temp_dir().join(format!("control_8k_settings_{}", std::process::id())).join(name));
    }
    Some(dirs::config_dir()?.join(FOLDER).join(name))
}

const BOX: &str = "config";
const HOME: &str = "home";

/// What is kept under a name.
enum Kept<T> {
    /// Nothing yet.
    Nothing,
    /// The content, also as it stands in the file.
    Good(T, Vec<u8>),
    /// There is something, but neither the file nor its copy can be read. Both are put aside.
    Damaged,
}

fn place(name: &str, what: &str) -> std::io::Result<PathBuf> {
    file(&format!("{name}{what}.json")).ok_or_else(|| std::io::Error::other("no config folder"))
}

/// Reads a file; one that is busy, for example with a virus scanner, a few times.
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    patient(|| std::fs::read(path))
}

/// Repeats what fails for another reason than a missing file.
fn patient<T>(f: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..4 {
        match f() {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::thread::sleep(std::time::Duration::from_millis(50)),
            other => return other,
        }
    }
    f()
}

fn load_kept<T: DeserializeOwned>(name: &str) -> Kept<T> {
    let (Ok(first), Ok(copy)) = (place(name, ""), place(name, "-copy")) else { return Kept::Nothing };
    let mut bad = vec![];
    for path in [&first, &copy] {
        let content = match read(path) {
            Ok(data) => serde_json::from_slice(&data).map(|t| (t, data)).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => Err(e.to_string()),
        };
        match content {
            Ok((t, data)) => {
                // Both are alike again: after a damage, after a power cut between the two, and for a file from before 0.3.3.
                let other = if path == &first { &copy } else { &first };
                if !std::fs::read(other).is_ok_and(|o| o == data)
                    && let Err(e) = write_private(other, &data)
                {
                    eprintln!("cannot write {}: {e}", other.display());
                }
                return Kept::Good(t, data);
            }
            Err(e) => {
                eprintln!("cannot read {}: {e}", path.display());
                bad.push(path);
            }
        }
    }
    // Never written over: perhaps something in it can still be saved.
    if let (Some(path), Ok(aside)) = (bad.first(), place(name, "-damaged")) {
        let _ = std::fs::rename(path, aside);
        bad.iter().skip(1).for_each(|path| drop(std::fs::remove_file(path)));
        return Kept::Damaged;
    }
    Kept::Nothing
}

/// Writes both files. The first one is on the disk for certain before the second one is touched.
fn save_kept<T: Serialize>(name: &str, t: &T) -> std::io::Result<Vec<u8>> {
    let data = serde_json::to_vec_pretty(t)?;
    write_private(&place(name, "")?, &data)?;
    if let Err(e) = put(&place(name, "-copy")?, &data, false) {
        eprintln!("cannot write the copy of {name}: {e}");
    }
    Ok(data)
}

/// The pairing with the Sync Box, or whether there was one that cannot be read any more.
pub fn load_or_damaged() -> Result<Option<Config>, ()> {
    match load_kept(BOX) {
        Kept::Good(config, _) => Ok(Some(config)),
        Kept::Nothing => Ok(None),
        Kept::Damaged => Err(()),
    }
}

/// Whether a Sync Box was paired, without reading what is kept.
pub fn has_box() -> bool {
    ["", "-copy"].iter().any(|what| place(BOX, what).is_ok_and(|p| p.exists()))
}

pub fn load() -> Option<Config> {
    load_or_damaged().ok().flatten()
}

pub fn save(config: &Config) -> std::io::Result<()> {
    save_kept(BOX, config).map(drop)
}

/// Everything beside the Sync Box: Bridges, the devices of the cinema and what happens to the lamps during a film.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    #[serde(deserialize_with = "known")]
    pub bridges: Vec<bridge::Paired>,
    /// In the order in which they are switched on. The Sync Box is always one of them.
    #[serde(deserialize_with = "known")]
    pub devices: Vec<Device>,
    /// Lamps without a Bridge.
    #[serde(deserialize_with = "known")]
    pub wiz: Vec<bridge::wiz::Lamp>,
    pub dim: Dim,
    /// Which page comes first.
    pub first: First,
    /// The Sync Box has answered when the app looked for it last.
    pub here: bool,
    /// The scenes used last, the newest first.
    pub recent: Vec<String>,
    /// Made when the first television is paired.
    pub identity: Option<Identity>,
    /// Devices in the home network that the pages for every day shall not speak of any more, by number or address.
    pub quiet: Vec<String>,
    /// Those that are not wanted at all. They are listed again when the user searches.
    pub hidden: Vec<String>,
}

/// An entry that only a later version knows must not cost all the others.
fn known<'de, T: DeserializeOwned, D: serde::Deserializer<'de>>(devices: D) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<serde_json::Value>::deserialize(devices)?.into_iter().filter_map(|d| serde_json::from_value(d).ok()).collect())
}

/// What comes first when the app is opened.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum First {
    Light,
    Sync,
    /// The lights, and the Sync Box while a film runs or when there is no lamp to switch.
    #[default]
    #[serde(other)]
    Auto,
}

/// The other lamps during a film.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Dim {
    pub on: bool,
    /// Percent; 0 switches them off.
    pub level: u32,
    /// The rooms by their numbers; `None` means those around the television.
    pub rooms: Option<Vec<String>>,
}

impl Default for Dim {
    fn default() -> Self {
        Self { on: true, level: 20, rooms: None }
    }
}

impl Default for Home {
    fn default() -> Self {
        Self { bridges: vec![], devices: vec![Device::new(Role::SyncBox, Kind::SyncBox, "", "")], wiz: vec![], dim: Dim::default(), first: First::Auto, here: true, recent: vec![], identity: None, quiet: vec![], hidden: vec![] }
    }
}

impl Home {
    /// The device with this number or address is not wanted.
    pub fn hide(&mut self, id: &str) {
        if !self.hidden.iter().any(|h| h == id) {
            self.hidden.push(id.into());
        }
    }
}

/// The Sync Box is always one of the devices.
fn with_box(mut home: Home) -> Home {
    if !home.devices.iter().any(|d| d.role == Role::SyncBox) {
        home.devices.extend(Home::default().devices);
    }
    home
}

/// Everything beside the Sync Box, the file as it was read, and whether there was one that cannot be read any more.
pub fn load_home() -> (Home, Vec<u8>, bool) {
    sweep(Some(std::time::Duration::from_secs(60)));
    match load_kept(HOME) {
        Kept::Good(home, data) => (with_box(home), data, false),
        Kept::Nothing => (Home::default(), vec![], false),
        Kept::Damaged => (Home::default(), vec![], true),
    }
}

/// What another window of the app has written since `known` was read or written. An error means that nobody can say, so nothing may be written over it.
pub fn newer_home(known: &[u8]) -> std::io::Result<Option<(Home, Vec<u8>)>> {
    match read(&place(HOME, "")?) {
        Ok(data) if data == known => Ok(None),
        // One that is damaged is written anew from what this window knows.
        Ok(data) => Ok(serde_json::from_slice(&data).ok().map(|home| (with_box(home), data))),
        // Both are gone: the app was removed together with its settings, and this window must not bring the keys back.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((!known.is_empty() && !place(HOME, "-copy")?.exists()).then(|| (Home::default(), vec![]))),
        Err(e) => Err(e),
    }
}

/// Gives the file as it stands there now.
pub fn save_home(home: &Home) -> std::io::Result<Vec<u8>> {
    save_kept(HOME, home)
}

/// Removes what a power cut has left of writing: such files can hold keys. `old`: only those that nobody can be writing any more.
fn sweep(old: Option<std::time::Duration>) {
    for path in file("").and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().map(|e| e.path()) {
        let age = || path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if path.extension().is_some_and(|e| e == "tmp") && old.is_none_or(|old| age().is_some_and(|a| a > old)) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Signs off from the box and deletes everything the app has kept. Returns whether the box still lists the app:
/// it could not be reached, or the pairing is older than the number that is needed for this.
pub fn forget() -> std::io::Result<bool> {
    let still_listed = load().is_some_and(|c| {
        let client = Client::new(&c.host, Some(c.token), c.cert_sha256);
        !c.registration.is_some_and(|id| matches!(patiently(|| client.unregister(&id)), Ok(()) | Err(Error::NotPaired)))
    });
    let folder = file("").ok_or_else(|| std::io::Error::other("no config folder"))?;
    let lamps = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
    let lamps = lamps.filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(LAMPS)));
    let kept = [BOX, HOME].iter().flat_map(|n| ["", "-copy", "-damaged"].map(|what| format!("{n}{what}")));
    let names = kept.chain(["theme", "language"].map(String::from));
    for path in names.map(|n| folder.join(n)).chain(lamps) {
        for path in [path.with_extension("json"), path] {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    sweep(None);
    let _ = std::fs::remove_dir(folder); // only when nothing else is in it
    Ok(still_listed)
}

/// Writes through a temporary file, readable by the current user only (Unix). Afterwards it is on the disk for certain.
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    put(path, data, true)
}

/// `certain`: waits until the disk has it.
fn put(path: &Path, data: &[u8], certain: bool) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id())); // another window may be writing too
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(data)?;
    if certain {
        file.sync_all()?;
    }
    drop(file);
    patient(|| std::fs::rename(&tmp, path))?;
    #[cfg(unix)]
    if certain {
        let _ = std::fs::File::open(folder).and_then(|f| f.sync_all()); // the new name too
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_unknown_kind_of_device_costs_only_itself() {
        let text = r#"{"devices": [{"role": "tv", "kind": "hologram", "host": "10.0.0.9", "name": "?", "pause": 5, "takes_part": true}, {"role": "tv", "kind": "android-tv", "host": "10.0.0.2", "name": "TV", "pause": 5, "takes_part": true}]}"#;
        let home: super::Home = serde_json::from_str(text).unwrap();
        assert_eq!(home.devices.len(), 1);
        assert!(home.dim.on && home.here && home.first == super::First::Auto, "a file from before knows nothing of the order");
        let home: super::Home = serde_json::from_str(r#"{"first": "something new"}"#).unwrap();
        assert_eq!(home.first, super::First::Auto);
    }

    #[test]
    fn what_is_kept_survives_damage() {
        use super::*;
        type Few = Vec<u32>;
        let read = |name: &str, what: &str| std::fs::read(place(name, what).unwrap()).ok();
        assert!(matches!(load_kept::<Few>("nothing"), Kept::Nothing));
        // A file from before 0.3.3 gets its copy.
        write_private(&place("old", "").unwrap(), b"[1]").unwrap();
        assert!(matches!(load_kept::<Few>("old"), Kept::Good(v, _) if v == [1]));
        assert_eq!(read("old", "-copy").unwrap(), b"[1]");
        // The power fails between the two: the first one is newer.
        write_private(&place("old", "").unwrap(), b"[2]").unwrap();
        assert!(matches!(load_kept::<Few>("old"), Kept::Good(v, _) if v == [2]));
        assert_eq!(read("old", "-copy").unwrap(), b"[2]");
        for bad in [None, Some("")] {
            match bad {
                None => std::fs::remove_file(place("old", "").unwrap()).unwrap(),
                Some(t) => std::fs::write(place("old", "").unwrap(), t).unwrap(),
            }
            assert!(matches!(load_kept::<Few>("old"), Kept::Good(v, _) if v == [2]));
            assert_eq!(read("old", "").unwrap(), b"[2]");
        }
        std::fs::write(place("old", "").unwrap(), "[2").unwrap();
        std::fs::write(place("old", "-copy").unwrap(), "[").unwrap();
        assert!(matches!(load_kept::<Few>("old"), Kept::Damaged));
        assert_eq!((read("old", ""), read("old", "-copy"), read("old", "-damaged").unwrap()), (None, None, b"[2".to_vec()));
        // Removing something removes it from both.
        save_kept("old", &vec![3]).unwrap();
        assert_eq!(read("old", ""), read("old", "-copy"));
    }

    #[test]
    fn private_file_is_replaced() {
        let path = std::env::temp_dir().join(format!("control_8k_test_{}", std::process::id())).join("config.json");
        super::write_private(&path, b"one").unwrap();
        super::write_private(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

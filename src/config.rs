//! Address, access token and pinned certificate, kept in the user's config folder.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api::{Client, Error, patiently};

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

/// A file in the app's config folder.
pub fn file(name: &str) -> Option<PathBuf> {
    Some(dirs::config_dir()?.join(FOLDER).join(name))
}

fn path() -> Option<PathBuf> {
    file("config.json")
}

pub fn load() -> Option<Config> {
    serde_json::from_slice(&std::fs::read(path()?).ok()?).ok()
}

pub fn save(config: &Config) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("no config folder"))?;
    write_private(&path, &serde_json::to_vec_pretty(config)?)
}

/// Signs off from the box and deletes everything the app has kept. Returns whether the box still lists the app:
/// it could not be reached, or the pairing is older than the number that is needed for this.
pub fn forget() -> std::io::Result<bool> {
    let still_listed = load().is_some_and(|c| {
        let client = Client::new(&c.host, Some(c.token), c.cert_sha256);
        !c.registration.is_some_and(|id| matches!(patiently(|| client.unregister(&id)), Ok(()) | Err(Error::NotPaired)))
    });
    for name in ["config", "theme", "language"] {
        let path = file(name).ok_or_else(|| std::io::Error::other("no config folder"))?;
        for path in [path.with_extension("json"), path.with_extension("tmp"), path] {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    if let Some(folder) = file("") {
        let _ = std::fs::remove_dir(folder); // only when nothing else is in it
    }
    Ok(still_listed)
}

/// Writes through a temporary file, readable by the current user only (Unix).
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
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

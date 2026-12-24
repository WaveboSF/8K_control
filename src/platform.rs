//! What belongs to Linux: the language of the desktop, and where the setup puts the app for this user.

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::{env, fs};

const ENTRY: &str = include_str!("../assets/control_8k.desktop");
const ICON: &[u8] = include_bytes!("../assets/icon256.png");
/// The licenses of the libraries; the other systems have them as a file beside the program.
pub const NOTICE: &str = concat!(include_str!("../LICENSE"), "\n", include_str!("../assets/NOTICE.txt"));

/// How long the system may keep the user busy with the question whether the app may use the network: Linux does not ask.
pub const PERMISSION: Duration = Duration::ZERO;

/// A phone or a tablet: the pages fill its screen, and it can be led to its Wi-Fi networks.
pub const PHONE: bool = false;

pub fn wifi() {}

/// Only a phone lets its display be changed by the app.
pub fn light() -> f32 {
    #[cfg(test)]
    return crate::display::tests::PHONE.with(|p| p.get());
    #[cfg(not(test))]
    0.25
}

pub fn set_light(_light: Option<f32>) {
    #[cfg(test)]
    crate::display::tests::GIVEN.with(|g| g.set(_light));
}

pub fn language() -> String {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_default()
}

/// The downloaded setup is the app itself in a file that ends with ".run".
pub fn is_setup(program: &Path) -> bool {
    program.extension().is_some_and(|e| e == "run")
}

/// The files of the installed app. All of them carry its own name, so no other program is touched.
pub struct Installation {
    pub program: PathBuf,
    icon: PathBuf,
    menu: PathBuf,
    /// Missing when the computer has no folder for the desktop.
    shortcut: Option<PathBuf>,
}

impl Installation {
    pub fn new() -> Result<Self> {
        let home = env::home_dir().filter(|h| h.is_absolute()).ok_or_else(|| Error::other("no home folder"))?;
        let data = dirs::data_dir().ok_or_else(|| Error::other("no data folder"))?;
        Ok(Self {
            program: home.join(".local/bin/control_8k"),
            icon: data.join("icons/hicolor/256x256/apps/control_8k.png"),
            menu: data.join("applications/control_8k.desktop"),
            shortcut: dirs::desktop_dir().filter(|d| d.is_dir() && *d != home).map(|d| d.join("8K_control.desktop")),
        })
    }

    pub fn exists(&self) -> bool {
        self.program.exists() || self.menu.exists()
    }

    /// Whether the app is on the desktop, or `None` where it cannot be.
    pub fn on_desktop(&self) -> Option<bool> {
        self.shortcut.as_ref().map(|s| s.exists())
    }

    pub fn install(&self, on_desktop: bool) -> Result<()> {
        let entry = ENTRY.replace("@BIN@", &quoted(&self.program)?);
        let own = Path::new("/proc/self/exe"); // readable even when the download has been deleted in the meantime
        if !matches!((own.canonicalize(), self.program.canonicalize()), (Ok(a), Ok(b)) if a == b) {
            put(&self.program, &fs::read(own)?, 0o755)?;
        }
        put(&self.icon, ICON, 0o644)?;
        put(&self.menu, entry.as_bytes(), 0o644)?;
        match &self.shortcut {
            Some(shortcut) if on_desktop => put(shortcut, entry.as_bytes(), 0o755)?,
            Some(shortcut) => delete(shortcut)?,
            None => {}
        }
        Ok(())
    }

    pub fn remove(&self) -> Result<()> {
        for path in [Some(&self.menu), self.shortcut.as_ref(), Some(&self.icon), Some(&self.program)].into_iter().flatten() {
            delete(path)?;
        }
        Ok(())
    }

    pub fn open(&self) -> Result<()> {
        Command::new(&self.program).spawn().map(drop)
    }
}

/// For the line "Exec": a folder may contain spaces, but none of the signs that have a meaning there.
fn quoted(path: &Path) -> Result<String> {
    match path.to_str() {
        Some(p) if !p.contains(|c: char| c.is_control() || "\"\\$`%".contains(c)) => Ok(format!("\"{p}\"")),
        _ => Err(Error::other(format!("unusual sign in {}", path.display()))),
    }
}

/// Writes next to the old file and then takes its place, so that a running app is not disturbed.
fn put(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
    let new = path.with_extension("new");
    let done = fs::write(&new, data).and_then(|()| fs::set_permissions(&new, fs::Permissions::from_mode(mode))).and_then(|()| fs::rename(&new, path));
    if done.is_err() {
        let _ = fs::remove_file(new);
    }
    done
}

fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

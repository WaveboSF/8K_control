//! Installs, removes and forgets in an empty home folder, without any box.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Home(PathBuf);

impl Home {
    /// The folder has a space in its name on purpose.
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("control 8k {name} {}", std::process::id()));
        fs::create_dir_all(home.join("Desktop")).unwrap();
        Self(home)
    }

    fn run(&self, program: &Path, args: &[&str]) -> i32 {
        let run = Command::new(program).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &self.0).args(args).output().unwrap();
        run.status.code().unwrap()
    }

    fn files(&self) -> Vec<String> {
        fn walk(folder: &Path, root: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                if entry.is_dir() { walk(&entry, root, found) } else { found.push(entry.strip_prefix(root).unwrap().display().to_string()) }
            }
        }
        let mut found = Vec::new();
        walk(&self.0, &self.0, &mut found);
        found.sort();
        found
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const APP: &str = env!("CARGO_BIN_EXE_control_8k");
const PROGRAM: &str = ".local/bin/control_8k";
const MENU: &str = ".local/share/applications/control_8k.desktop";
const ICON: &str = ".local/share/icons/hicolor/256x256/apps/control_8k.png";

#[test]
fn installs_updates_and_removes_only_its_own_files() {
    let home = Home::new("install");
    let foreign = [".local/bin/other", ".local/share/applications/other.desktop"];
    for file in foreign {
        let path = home.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "foreign").unwrap();
    }
    assert_eq!(home.run(Path::new(APP), &["--install"]), 0);
    let mut expected = [foreign[0], foreign[1], PROGRAM, MENU, ICON].map(str::to_owned).to_vec();
    expected.sort();
    assert_eq!(home.files(), expected);
    assert_eq!(fs::metadata(home.0.join(PROGRAM)).unwrap().permissions().mode() & 0o777, 0o755);
    let entry = fs::read_to_string(home.0.join(MENU)).unwrap();
    assert!(entry.contains(&format!("\nExec=\"{}\"\n", home.0.join(PROGRAM).display())));
    assert!(entry.contains(&format!("\nExec=\"{}\" --setup\n", home.0.join(PROGRAM).display())));

    // The installed app can update itself and remove itself.
    let installed = home.0.join(PROGRAM);
    assert_eq!(home.run(&installed, &["--install"]), 0);
    assert_eq!(fs::read(&installed).unwrap(), fs::read(APP).unwrap());
    assert_eq!(home.run(&installed, &["--remove"]), 0);
    assert_eq!(home.files(), foreign);
    assert_eq!(home.run(Path::new(APP), &["--remove"]), 0, "a second time does no harm");
}

#[test]
fn a_failed_installation_leaves_nothing_half_done() {
    let home = Home::new("failed");
    fs::create_dir_all(home.0.join(PROGRAM)).unwrap(); // a folder is in the way
    assert_eq!(home.run(Path::new(APP), &["--install"]), 1);
    assert!(home.files().is_empty());
}

#[test]
fn settings_stay_unless_they_are_to_go_too() {
    let home = Home::new("forget");
    let folder = home.0.join(".config/control_8k");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("theme"), "rose").unwrap();
    fs::write(folder.join("language"), "en").unwrap();
    assert_eq!(home.run(Path::new(APP), &["--install"]), 0);
    assert_eq!(home.run(Path::new(APP), &["--remove"]), 0);
    assert!(folder.join("theme").exists());

    // A pairing without the number for signing off: the settings go, and the exit code says that the box still lists the app.
    fs::write(folder.join("config.json"), r#"{"host":"127.0.0.1:9","token":"t","cert_sha256":null}"#).unwrap();
    fs::write(folder.join("foreign"), "foreign").unwrap();
    assert_eq!(home.run(Path::new(APP), &["--forget"]), 3);
    assert_eq!(home.files(), [".config/control_8k/foreign"]);
    fs::remove_file(folder.join("foreign")).unwrap();
    assert_eq!(home.run(Path::new(APP), &["--remove", "--forget"]), 0);
    assert!(!folder.exists());
}

#[test]
fn the_icon_on_the_desktop_is_kept_by_an_update() {
    let home = Home::new("desktop");
    fs::create_dir_all(home.0.join(".config")).unwrap();
    fs::write(home.0.join(".config/user-dirs.dirs"), "XDG_DESKTOP_DIR=\"$HOME/Desktop\"\n").unwrap();
    let icon = home.0.join("Desktop/8K_control.desktop");
    assert_eq!(home.run(Path::new(APP), &["--install"]), 0);
    assert!(!icon.exists());
    for args in [&["--install", "--desktop"][..], &["--install"]] {
        assert_eq!(home.run(Path::new(APP), args), 0);
        assert_eq!(fs::metadata(&icon).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert_eq!(home.run(Path::new(APP), &["--remove"]), 0);
    assert_eq!(home.files(), [".config/user-dirs.dirs"]);
}

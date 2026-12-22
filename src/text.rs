//! Every text the user sees, in one place, in German and English.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

use crate::{config, platform};

pub const TITLE: &str = "8K_control";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The program's icon, four bytes for each pixel, made from assets/icon.svg.
pub const ICON: &[u8] = include_bytes!("../assets/icon128.rgba");
pub const ICON_SIZE: usize = 128;

pub fn icon(ctx: &egui::Context) -> egui::TextureHandle {
    ctx.load_texture("icon", egui::ColorImage::from_rgba_unmultiplied([ICON_SIZE; 2], ICON), Default::default())
}

/// The languages by their codes, each with its own name for itself.
pub const LANGUAGES: [(&str, &str); 2] = [("de", "Deutsch"), ("en", "English")];

macro_rules! texts {
    ($($name:ident: $german:literal, $english:literal;)*) => {
        pub struct Texts { $(pub $name: &'static str),* }
        static GERMAN: Texts = Texts { $($name: $german),* };
        static ENGLISH: Texts = Texts { $($name: $english),* };
        #[cfg(test)]
        const PAIRS: &[(&str, &str, &str)] = &[$((stringify!($name), $german, $english)),*];
    };
}

texts! {
    info: "Info", "Info";
    about: "App zur Ansteuerung der Sync Box 8K im Heimnetz ohne Pipapo", "App to control the Sync Box 8K in your home network, without all the bells and whistles";
    copyright: "(c) S.F. 2026 · MIT-Lizenz · github.com/WaveboSF", "(c) S.F. 2026 · MIT License · github.com/WaveboSF";
    theme: "Thema", "Theme";
    connecting: "Verbinde …", "Connecting …";
    searching: "Suche die Sync Box im Heimnetz …", "Looking for the Sync Box in the home network …";
    not_paired: "Noch nicht mit der Sync Box gekoppelt.", "Not paired with the Sync Box yet.";
    not_found: "Keine Sync Box gefunden. Ist sie am Strom und im selben Heimnetz?", "No Sync Box found. Does it have power, and is it in the same home network?";
    press: "Jetzt den Knopf vorn an der Sync Box etwa 3 Sekunden halten, bis die LED grün blinkt. Nicht die Setup-Taste hinten!", "Now hold the button on the front of the Sync Box for about 3 seconds, until the LED blinks green. Not the setup button on the back!";
    find: "Sync Box suchen und koppeln", "Find and pair the Sync Box";
    address: "Oder Adresse eingeben:", "Or enter its address:";
    pair: "Koppeln", "Pair";
    cancel: "Abbrechen", "Cancel";
    offline: "Die Sync Box antwortet nicht. Ist sie am Strom und im WLAN?", "The Sync Box does not answer. Does it have power and Wi-Fi?";
    wrong_cert: "Unter dieser Adresse antwortet ein anderes Gerät als deine Sync Box. Zur Sicherheit sende ich nichts. Nach einem Austausch der Box bitte neu koppeln.", "Another device than your Sync Box answers at this address. To be safe, nothing is sent. If the box was replaced, please pair again.";
    error: "Die Sync Box meldet einen Fehler:", "The Sync Box reports an error:";
    repair: "Neu koppeln", "Pair again";
    refused: "Das hat die Sync Box nicht angenommen.", "The Sync Box did not accept that.";
    sync_on: "Sync läuft – ausschalten", "Sync is on – turn off";
    sync_off: "Sync einschalten", "Turn sync on";
    lights: "Lampen", "lights";
    no_bridge: "Keine Verbindung zur Bridge", "No connection to the bridge";
    no_signal: "kein Bildsignal", "no picture signal";
    mode: "Modus", "Mode";
    video: "Film", "Video";
    game: "Spiel", "Game";
    music: "Musik", "Music";
    intensity: "Intensität", "Intensity";
    subtle: "Sanft", "Subtle";
    moderate: "Mittel", "Moderate";
    high: "Stark", "High";
    intense: "Intensiv", "Intense";
    brightness: "Helligkeit", "Brightness";
    percent: " %", "%";
    input: "HDMI-Eingang", "HDMI input";
    idle: "aus", "off";
    ready: "bereit", "ready";
    software: "Software der Sync Box", "Sync Box software";
    auto_update: "Updates automatisch installieren", "Install updates automatically";
    check: "Nach Update suchen", "Check for an update";
    up_to_date: "Kein neueres Update gefunden.", "No newer update found.";
    install: "installieren", "Install";
    confirm: "Das dauert einige Minuten. Die Box darf dabei nicht vom Strom getrennt werden. Jetzt installieren?", "This takes a few minutes. The box must keep its power meanwhile. Install now?";
    yes: "Ja, installieren", "Yes, install";
    setup: "Für dein Benutzerkonto, ohne Administratorrechte.", "For your account, no administrator rights needed.";
    on_desktop: "Symbol auf dem Desktop", "Icon on the desktop";
    open_after: "Danach öffnen", "Open afterwards";
    set_up: "Installieren", "Install";
    renew: "Aktualisieren", "Update";
    installed: "8K_control ist installiert.", "8K_control is installed.";
    remove_ask: "Entfernen …", "Remove …";
    remove: "Entfernen", "Remove";
    removed: "8K_control ist entfernt.", "8K_control is removed.";
    forget: "Auch Einstellungen und Kopplung löschen", "Delete settings and pairing too";
    forget_yes: "Die App meldet sich dann an der Sync Box ab. Nach einer neuen Installation musst du wieder koppeln.", "The app then signs off from the Sync Box. After a new installation you have to pair again.";
    forget_no: "Thema, Sprache und Kopplung bleiben für eine spätere Installation erhalten.", "Theme, language and pairing are kept for a later installation.";
    still_listed: "Die Sync Box hat die Abmeldung nicht bestätigt. Dort bleibt ein alter Eintrag stehen, sein Schlüssel ist hier gelöscht.", "The Sync Box did not confirm the sign-off. An old entry stays there, its key is deleted here.";
    working: "Einen Moment …", "One moment …";
    close: "Schließen", "Close";
    failed: "Das hat nicht geklappt:", "That did not work:";
    updating: "Das Update läuft. Bitte die Box nicht vom Strom trennen und keinen Knopf drücken.", "The update is running. Please keep the box powered and press no button.";
}

static IS_GERMAN: AtomicBool = AtomicBool::new(true);

/// The texts in the language of the app.
pub fn t() -> &'static Texts {
    if IS_GERMAN.load(Ordering::Relaxed) { &GERMAN } else { &ENGLISH }
}

/// The code of the language of the app.
pub fn language() -> &'static str {
    LANGUAGES[usize::from(!IS_GERMAN.load(Ordering::Relaxed))].0
}

pub fn set_language(code: &str) {
    IS_GERMAN.store(is_german(code), Ordering::Relaxed);
}

/// The language the user has chosen, else that of the computer: German or, for every other one, English.
pub fn load_language() {
    let chosen = config::file("language").and_then(|p| std::fs::read_to_string(p).ok());
    let chosen = chosen.filter(|c| LANGUAGES.iter().any(|l| l.0 == c.trim()));
    set_language(&chosen.unwrap_or_else(platform::language));
}

pub fn save_language(code: &str) {
    if let Some(path) = config::file("language")
        && let Err(e) = config::write_private(&path, code.as_bytes())
    {
        eprintln!("cannot save the language: {e}");
    }
}

/// For "de", "de_AT.UTF-8", "de:en" or "de-CH".
fn is_german(code: &str) -> bool {
    code.trim().split(['_', '-', '.', ':', '@']).next().is_some_and(|l| l.eq_ignore_ascii_case("de"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_is_known_by_every_form_of_its_code() {
        assert!(["de", "de\n", "DE", "de_DE.UTF-8", "de_AT@euro", "de:en", "de-CH"].iter().all(|c| is_german(c)));
        assert!(["", "C", "C.UTF-8", "en", "en_US.UTF-8", "en:de", "den", "fr_FR"].iter().all(|c| !is_german(c)));
    }

    #[test]
    fn both_languages_end_their_sentences_alike() {
        for (name, german, english) in PAIRS {
            let end = |s: &str| s.chars().last().filter(|c| !c.is_alphanumeric());
            assert_eq!(end(german), end(english), "{name}");
        }
    }
}

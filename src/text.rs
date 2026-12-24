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
    home: "8K_control: zur ersten Seite", "8K_control: to the first page";
    pair_all: "Alle koppeln", "Pair all";
    pair_one: "{} koppeln", "Pair {}";
    to_devices: "Zu den Geräten", "To the devices";
    pair_these: "Danach nur die Knöpfe an den Geräten drücken", "Then just press the buttons on the devices";
    pairing_waits: "Wartet auf dich …", "Waiting for you …";
    look_for: "Geräte suchen", "Look for devices";
    look_for_below: "Das Gerät vorher einschalten", "Turn the device on first";
    look_on: "Weiter suchen", "Look for more";
    looks: "Sucht …", "Searching …";
    not_wanted: "Nicht mehr anbieten", "Do not offer it any more";
    not_there: "Nicht dabei? Einschalten und noch einmal suchen, oder die Adresse eingeben:", "Not there? Turn it on and search again, or enter its address:";
    looking: "Sucht nach Geräten …", "Searching for devices …";
    looking_below: "Das dauert etwa zehn Sekunden", "This takes about ten seconds";
    new_found: "Hier gefunden", "Found here";
    all_paired: "Gekoppelt", "Paired";
    paired_order: "Gekoppelt · schaltet in dieser Reihenfolge ein", "Paired · turns on in this order";
    done: "Fertig", "Done";
    done_below: "Alles ist gekoppelt und bleibt gespeichert", "Everything is paired and stays saved";
    done_but_tvs: "Die Fernseher unten bitte einzeln koppeln", "Please pair the TVs below one by one";
    once_more: "Einmal neu koppeln, dann geht alles wie vorher.", "Pair it once more, then everything works as before.";
    bridge_forgot: "Die Hue Bridge kennt die App nicht mehr.", "The Hue Bridge does not know the app any more.";
    count_paired: "Geräte gekoppelt", "devices paired";
    one_paired: "Gerät gekoppelt", "device paired";
    at_devices: "Das Koppeln läuft noch", "Pairing is still going on";
    none_there: "Hier ist gerade keine zu sehen.", "None is to be seen here just now.";
    none_yet: "Noch kein Gerät gekoppelt", "No device paired yet";
    was_found: "gefunden", "found";
    boxes: "Sync Boxen", "Sync Boxes";
    missed: "Hat nicht geklappt.", "That did not work.";
    later: "Nicht mehr anbieten", "Do not offer again";
    show: "Zeigen", "Show";
    damaged: "Die gespeicherten Kopplungen sind beschädigt und lassen sich nicht lesen. Bitte neu koppeln. Die alte Datei ist aufgehoben.", "The saved pairings are damaged and cannot be read. Please pair again. The old file has been put aside.";
    about: "App zur Ansteuerung der Sync Box 8K im Heimnetz ohne Pipapo", "App to control the Sync Box 8K in your home network, without all the bells and whistles";
    copyright: "(c) S.F. 2026 · MIT-Lizenz · github.com/WaveboSF", "(c) S.F. 2026 · MIT License · github.com/WaveboSF";
    theme: "Thema", "Theme";
    auto_theme: "Automatik", "Automatic";
    follow_lamps: "Automatik: passend zu den Lampen", "Automatic: matches the lamps";
    options: "Optionen", "Options";
    first_page: "Zuerst zeigen", "Show first";
    automatic: "Automatisch", "Automatic";
    first_auto: "Das Licht. Läuft gerade ein Film, die Sync Box.", "The lights. While a film is running, the Sync Box.";
    first_light: "Immer das Licht.", "Always the lights.";
    first_sync: "Immer die Sync Box, auch wenn sie nicht antwortet.", "Always the Sync Box, even when it does not answer.";
    language: "Sprache", "Language";
    forgotten: "Die Sync Box kennt die App nicht mehr.", "The Sync Box does not know the app any more.";
    forgot: "Kennt die App nicht mehr.", "Does not know the app any more.";
    connecting: "Verbinde …", "Connecting …";
    not_paired: "Noch keine Sync Box gekoppelt.", "No Sync Box paired yet.";
    press: "Jetzt den Knopf vorn 3 Sekunden halten, bis er grün blinkt. Nicht die Taste hinten!", "Now hold the button on the front for 3 seconds, until it blinks green. Not the one on the back!";
    pair: "Koppeln", "Pair";
    cancel: "Abbrechen", "Cancel";
    offline: "Die Sync Box antwortet nicht. Ist sie am Strom und im WLAN? Bist du selbst im Heimnetz, nicht im Gast-WLAN?", "The Sync Box does not answer. Does it have power and Wi-Fi? Are you in the home network yourself, not in the guest Wi-Fi?";
    wrong_cert: "Unter dieser Adresse antwortet ein anderes Gerät als deine Sync Box. Zur Sicherheit sende ich nichts. Nach einem Austausch der Box bitte neu koppeln.", "Another device than your Sync Box answers at this address. To be safe, nothing is sent. If the box was replaced, please pair again.";
    error: "Die Sync Box meldet einen Fehler:", "The Sync Box reports an error:";
    repair: "Neu koppeln", "Pair again";
    refused: "Das hat die Sync Box nicht angenommen.", "The Sync Box did not accept that.";
    sync_off: "Sync einschalten", "Turn sync on";
    sync_running: "Sync läuft", "Sync is on";
    to_hue: "Ausschalten und zum Licht wechseln", "Turn off and go to the lights";
    to_sync: "Kino an, das Licht folgt dem Bild", "Cinema on, the light follows the picture";
    starting: "Schaltet der Reihe nach ein …", "Turning on one after the other …";
    starting_below: "Antippen zum Abbrechen", "Tap to cancel";
    hue_status: "Alle Räume · Sync ist aus", "All rooms · sync is off";
    hue_status_sync: "Alle Räume · Sync läuft", "All rooms · sync is on";
    ending: "Schaltet der Reihe nach aus …", "Turning off one after the other …";
    cinema_off: "Kino einschalten", "Turn the cinema on";
    cinema_off_below: "Ein Gerät nach dem anderen", "One device after the other";
    cinema_running: "Kino läuft", "The cinema is on";
    light: "Licht", "Lights";
    recent: "Zuletzt benutzt", "Last used";
    scenes: "Szenen", "Scenes";
    colour: "Farbe", "Colour";
    white: "Weißton", "White tone";
    more: "Szenen und Lampen", "scenes and lamps";
    more_colour: "Farbe wählen", "choose a colour";
    back: "Zurück zu allen Räumen", "Back to all rooms";
    no_bridge_yet: "Noch keine Hue Bridge gekoppelt.", "No Hue Bridge paired yet.";
    press_bridge: "Jetzt den runden Knopf oben drücken.", "Now press the round button on top.";
    bridge_refused: "Das hat die Hue Bridge nicht angenommen.", "The Hue Bridge did not accept that.";
    wiz_refused: "Das hat die WiZ-Lampe nicht angenommen. In der WiZ-App unter Einstellungen > Sicherheit muss die lokale Steuerung ganz erlaubt sein.", "The WiZ lamp did not accept that. In the WiZ app, Settings > Security must fully allow local control.";
    relink: "Verbindung wiederherstellen", "Restore the connection";
    relink_below: "Startet die Sync Box neu. Das Bild ist dabei kurz weg.", "Restarts the Sync Box. The picture is gone for a moment.";
    cinema: "Kino", "Cinema";
    tv: "Fernseher", "TV";
    amplifier: "Verstärker", "Amplifier";
    player: "Player", "Player";
    on: "an", "on";
    waiting: "wartet", "waiting";
    switching: "schaltet …", "switching …";
    unclear: "bereit", "ready";
    silent: "keine Antwort", "no answer";
    no_answer: "Antwortet nicht.", "Does not answer.";
    not_reached: "nicht erreichbar", "not reachable";
    elsewhere: "Du bist in einem anderen Netz", "You are in a different network";
    nowhere: "Du hast gerade kein Netz", "You have no network right now";
    only_at_home: "Deine Geräte sind nur im Heimnetz zu erreichen, nicht im Gast-WLAN oder über mobile Daten.", "Your devices can only be reached in your home network, not in the guest Wi-Fi or over mobile data.";
    choose_wifi: "WLAN wählen", "Choose Wi-Fi";
    too_slow: "Hat nicht rechtzeitig reagiert.", "Did not react in time.";
    pair_again: "Kennt die App nicht mehr. Bitte unter „Geräte“ neu koppeln.", "Does not know the app any more. Please pair it again under “Devices”.";
    no_sync: "Die Sync Box hat Sync nicht eingeschaltet.", "The Sync Box did not turn sync on.";
    cannot_save: "Die Einstellungen lassen sich nicht speichern.", "The settings cannot be saved.";
    hint_lyngdorf: "Damit er sich über das Netz einschalten lässt, dort einmal einstellen: Setup > System Configuration > General Setup > Power management > Network Stand-by.", "To let the network turn it on, set this there once: Setup > System Configuration > General Setup > Power management > Network Stand-by.";
    hint_denon: "Damit er sich über das Netz einschalten lässt, dort einmal einstellen: Netzwerk > Netzwerk-Steuerung > Immer ein.", "To let the network turn it on, set this there once: Network > Network Control > Always On.";
    hint_dune: "Damit er sich über das Netz einschalten lässt, darf er beim Ausschalten nur in den Software-Standby gehen: Einstellungen > Sonstiges > Energieverwaltung.", "To let the network turn it on, it may only go to software standby when turned off: Setup > Misc > Power Management.";
    hint_tv: "Bitte einmal mit der Fernbedienung einschalten. In den Einstellungen des Geräts muss das Einschalten über das Netz erlaubt sein.", "Please turn it on once with its remote control. The settings of the device must allow turning it on over the network.";
    still: "noch", "in";
    rooms: "Räume", "Rooms";
    one_room: "Raum", "Room";
    room_n: "Raum", "room";
    rooms_n: "Räume", "rooms";
    lamp_n: "Lampe", "light";
    one_lamp: "Lampe", "Light";
    no_lamps: "keine Lampen", "no lights";
    no_room: "Ohne Raum", "In no room";
    rooms_on: "an", "on";
    zones: "Zonen", "Zones";
    all_off: "Alle Lampen aus", "All lights off";
    both_makes: "Hue und WiZ", "Hue and WiZ";
    none_lit: "Es ist keine Lampe an", "No light is on";
    ends_sync: "beendet auch Sync", "ends sync, too";
    only_sync: "Beendet auch Sync", "Ends sync, too";
    again: "Wieder an wie vorher", "On again as before";
    as_at: "Stand von", "as of";
    clock: " Uhr", "";
    and: "und", "and";
    wiz_lamps: "WiZ-Lampen", "WiZ lights";
    wiz_found: "gefunden · keine Kopplung nötig", "found · no pairing needed";
    wiz_film: "Im Film aus, danach wieder wie vorher", "Off during a film, then as before";
    wiz_which: "Diese Lampen, wenn sie an sind", "These lights, when they are on";
    wiz_new: "WiZ-Lampen gefunden. Sie stehen schon unter „Licht“. Fehlt noch etwas, dann dort die Adresse eingeben:", "WiZ lights found. They are already on the page “Lights”. If something is still missing, enter its address:";
    leaving: "Das Fenster schließt sich, sobald alles geschaltet ist. Noch einmal schließen beendet sofort.", "The window closes as soon as everything is switched. Closing it again ends at once.";
    earlier: "Früher schalten", "Switch earlier";
    devices: "Geräte", "Devices";
    nothing_new: "Nichts Neues gefunden. Ist das Gerät an? Bist du im Heimnetz, nicht im Gast-WLAN? Sonst noch einmal suchen, oder die Adresse eingeben:", "Nothing new found. Is the device on? Are you in the home network, not in the guest Wi-Fi? Otherwise search again, or enter its address:";
    search: "Suchen", "Search";
    one_moment: "Einen Moment …", "One moment …";
    tv_code: "Der Fernseher zeigt jetzt einen Code:", "The TV now shows a code:";
    wrong_code: "Der Code stimmt nicht. Bitte noch einmal:", "The code is wrong. Please try again:";
    dim_others: "Andere Hue-Lampen im Film dimmen", "Dim the other Hue lights in a film";
    dim_to: "Helligkeit im Film", "Brightness during the film";
    dim_rooms: "In diesen Räumen, wenn sie an sind", "In these rooms, when they are on";
    brighter: "Heller", "Brighter";
    darker: "Dunkler", "Darker";
    paired: "gekoppelt", "paired";
    takes_part: "schaltet mit", "takes part";
    what_is_it: "Was ist das?", "What is this?";
    change_kind: "Gerätetyp ändern", "Change the type";
    then: "danach", "then";
    longer: "Länger warten", "Wait longer";
    shorter: "Kürzer warten", "Wait less";
    lights: "Lampen", "lights";
    lamps: "Lampen", "Lights";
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
    forget_yes: "Die App meldet sich dann an der Sync Box ab. An Hue Bridge und Fernseher bleibt ein alter Eintrag, der Schlüssel dazu ist gelöscht. Nach einer neuen Installation musst du wieder koppeln.", "The app then signs off from the Sync Box. An old entry stays on Hue Bridge and TV, but the key to it is deleted. After a new installation you have to pair again.";
    forget_no: "Thema, Sprache und Kopplung bleiben für eine spätere Installation erhalten.", "Theme, language and pairing are kept for a later installation.";
    still_listed: "Die Sync Box hat die Abmeldung nicht bestätigt. Dort bleibt ein alter Eintrag stehen, sein Schlüssel ist hier gelöscht.", "The Sync Box did not confirm the sign-off. An old entry stays there, its key is deleted here.";
    working: "Einen Moment …", "One moment …";
    close: "Schließen", "Close";
    delete: "Löschen", "Delete";
    failed: "Das hat nicht geklappt:", "That did not work:";
    updates: "Das Update läuft", "The update is running";
    updating: "Das Update läuft. Bitte die Box nicht vom Strom trennen und keinen Knopf drücken.", "The update is running. Please keep the box powered and press no button.";
}

static IS_GERMAN: AtomicBool = AtomicBool::new(true);

/// The time of day here at this moment, given in seconds since 1970.
pub fn clock(seconds: u64) -> String {
    let (hour, minute) = local(seconds);
    format!("{hour}:{minute:02}{}", t().clock)
}

fn local(seconds: u64) -> (u32, u32) {
    /// The begin of what the system writes, and more than enough room for the rest of it.
    #[repr(C)]
    #[derive(Default)]
    struct Time {
        second: i32,
        minute: i32,
        hour: i32,
        rest: [u64; 12],
    }
    unsafe extern "C" {
        fn localtime_r(seconds: *const i64, to: *mut Time) -> *mut Time;
    }
    let mut time = Time::default();
    // SAFETY: both point to values of this function that are large enough, and nothing keeps them.
    unsafe { localtime_r(&(seconds as i64), &mut time) };
    (time.hour as u32, time.minute as u32)
}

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
    fn the_clock_tells_the_time_here() {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        let minutes = |s: u64| { let (h, m) = local(s); assert!(h < 24 && m < 60); h * 60 + m };
        for (later, by) in [(0, 0), (60, 1), (3600, 60), (24 * 3600, 0)] {
            assert_eq!((minutes(now + later) + 1440 - minutes(now)) % 1440, by);
        }
        let zone = (minutes(now) + 1440 - (now / 60 % 1440) as u32) % 1440;
        assert_eq!(zone % 15, 0, "as many quarters of an hour away from the time in Greenwich");
        #[cfg(unix)]
        {
            let date = std::process::Command::new("date").arg("+%H %M").output().unwrap();
            let date: Vec<u32> = String::from_utf8(date.stdout).unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect();
            let after = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
            assert!([now, after].iter().any(|s| local(*s) == (date[0], date[1])));
        }
    }

    #[test]
    fn both_languages_end_their_sentences_alike() {
        for (name, german, english) in PAIRS {
            let end = |s: &str| s.chars().last().filter(|c| !c.is_alphanumeric() && *c != '}');
            assert_eq!(end(german), end(english), "{name}");
            assert_eq!(german.contains("{}"), english.contains("{}"), "{name}: the place for a name");
        }
    }
}
